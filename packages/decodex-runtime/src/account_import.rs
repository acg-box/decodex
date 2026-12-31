//! Bounded private credential-source reader for enrollment and explicit import.

use std::{
	env,
	fs::{self, File, OpenOptions},
	io::{Read as _, Take},
	mem,
	os::unix::fs::{MetadataExt as _, OpenOptionsExt as _},
	path::{Component, Path, PathBuf},
};

use base64::{
	Engine as _,
	engine::general_purpose::{URL_SAFE, URL_SAFE_NO_PAD},
};
use libc::{O_CLOEXEC, O_NOFOLLOW};
use serde::{Deserialize, de::IgnoredAny};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use crate::host_credentials::{CredentialSecretBundle, NativeLogin, OAuthProvenance};
use decodex_core::{AccountProvider, ProviderIdentity};

const MAX_CREDENTIAL_FILE_BYTES: u64 = 256 * 1_024;
const MAX_TOKEN_BYTES: usize = 64 * 1_024;
const MAX_PROVIDER_ACCOUNT_ID_BYTES: usize = 512;
const MAX_PLAN_TYPE_BYTES: usize = 64;
const MAX_EMAIL_BYTES: usize = 320;

/// Parsed complete credential input retained only until the Account Service writes the vault.
pub(crate) struct ImportedCredential {
	pub provider: ProviderIdentity,
	pub bundle: CredentialSecretBundle,
}

pub(crate) struct DecodedChatgptIdentity {
	pub provider: ProviderIdentity,
	pub provider_email: Option<String>,
	pub plan_type: Option<String>,
}

#[derive(Deserialize)]
struct SourceMode {
	auth_mode: Option<String>,
	schema: Option<String>,
	personal_access_token: Option<IgnoredAny>,
}

#[derive(Deserialize, Zeroize, ZeroizeOnDrop)]
#[serde(deny_unknown_fields)]
struct PersonalAccessTokenSource {
	auth_mode: Option<String>,
	schema: Option<String>,
	provider: Option<String>,
	personal_access_token: String,
	#[serde(rename = "OPENAI_API_KEY")]
	api_key: Option<String>,
	#[zeroize(skip)]
	tokens: Option<IgnoredAny>,
	last_refresh: Option<String>,
	#[zeroize(skip)]
	agent_identity: Option<IgnoredAny>,
	#[zeroize(skip)]
	bedrock_api_key: Option<IgnoredAny>,
}

#[derive(Deserialize, Zeroize, ZeroizeOnDrop)]
#[serde(deny_unknown_fields)]
struct SharedCodexAuth {
	auth_mode: Option<String>,
	#[serde(rename = "OPENAI_API_KEY")]
	api_key: Option<String>,
	tokens: SharedCodexTokens,
	last_refresh: Option<String>,
}

#[derive(Deserialize, Zeroize, ZeroizeOnDrop)]
#[serde(deny_unknown_fields)]
struct SharedCodexTokens {
	id_token: String,
	access_token: String,
	refresh_token: String,
	account_id: String,
	oauth_provenance: Option<OAuthProvenance>,
	login_owner_id: Option<String>,
}

#[derive(Deserialize, Zeroize, ZeroizeOnDrop)]
#[serde(deny_unknown_fields)]
struct VersionedImport {
	schema: String,
	provider: String,
	provider_account_id: String,
	provider_email: Option<String>,
	access_token: String,
	refresh_token: String,
	id_token: Option<String>,
	plan_type: Option<String>,
	token_type: String,
	access_token_expires_at_unix_micros: i64,
}

#[derive(Deserialize, Zeroize, ZeroizeOnDrop)]
struct IdentityClaims {
	email: Option<String>,
	#[serde(rename = "https://api.openai.com/auth")]
	authority: Option<IdentityAuthority>,
}

#[derive(Deserialize, Zeroize, ZeroizeOnDrop)]
struct IdentityAuthority {
	chatgpt_account_id: Option<String>,
	chatgpt_plan_type: Option<String>,
}

#[derive(Deserialize)]
struct ExpiryClaims {
	exp: i64,
}

// Keep subject claims separate from email, plan and expiration. Either OAuth
// token can identify the user, and access tokens need not carry profile fields.
#[derive(Deserialize, Zeroize, ZeroizeOnDrop)]
struct SubjectClaims {
	#[serde(rename = "https://api.openai.com/auth")]
	authority: Option<SubjectAuthority>,
}

#[derive(Deserialize, Zeroize, ZeroizeOnDrop)]
struct SubjectAuthority {
	chatgpt_account_id: Option<String>,
	chatgpt_user_id: Option<String>,
	user_id: Option<String>,
	#[serde(default)]
	chatgpt_account_is_fedramp: bool,
}
impl SubjectAuthority {
	fn read(token: &str) -> Result<Option<Self>, CredentialImportError> {
		validate_token(token)?;

		let mut claims: SubjectClaims = decode_claims(token)?;

		Ok(claims.authority.take())
	}

	fn user(mut self) -> Result<Option<Zeroizing<String>>, CredentialImportError> {
		// Match Codex token_data.rs precedence for older grants.
		let Some(user) = self.chatgpt_user_id.take().or_else(|| self.user_id.take()) else {
			return Ok(None);
		};
		let user = Zeroizing::new(user);

		validate_scalar(&user, MAX_PROVIDER_ACCOUNT_ID_BYTES)?;

		Ok(Some(user))
	}
}

/// Local input before a PAT has been hydrated by the account-service network owner.
pub(crate) enum CredentialSource {
	Oauth(Box<ImportedCredential>),
	PersonalAccessToken(Zeroizing<String>),
}

/// Closed private-source failure. No variant contains a path or credential value.
#[derive(Debug)]
pub(crate) enum CredentialImportError {
	InvalidSource,
	UnsafeSource,
	Unavailable,
	InvalidCredential,
	ProviderMismatch,
	Store,
}

/// Read the normal Codex-owned shared auth file without modifying it.
pub(crate) fn read_shared_codex_credential() -> Result<CredentialSource, CredentialImportError> {
	let home = env::var_os("HOME")
		.filter(|value| !value.is_empty())
		.ok_or(CredentialImportError::UnsafeSource)?;

	parse_shared_codex_source(&read_credential_file(&PathBuf::from(home).join(".codex/auth.json"))?)
}

/// Read one explicit owner-private source selected by a credential-negative descriptor.
pub(crate) fn read_explicit_credential_file(
	descriptor: &str,
) -> Result<CredentialSource, CredentialImportError> {
	parse_versioned_source(&read_explicit_source(descriptor)?)
}

/// Read only the OAuth grant from a completed, private Codex login.
/// Browser sign-in can also write an API key. It is never installed or used for refresh.
pub(crate) fn read_login_credential_file(
	descriptor: &str,
) -> Result<ImportedCredential, CredentialImportError> {
	let bytes = read_explicit_source(descriptor)?;
	let auth: SharedCodexAuth =
		serde_json::from_slice(&bytes).map_err(|_| CredentialImportError::InvalidCredential)?;

	if auth.auth_mode.as_deref() != Some("chatgpt") {
		return Err(CredentialImportError::InvalidCredential);
	}

	import_oauth_grant(auth)
}

pub(crate) fn parse_shared_codex_source(
	bytes: &[u8],
) -> Result<CredentialSource, CredentialImportError> {
	let mode: SourceMode =
		serde_json::from_slice(bytes).map_err(|_| CredentialImportError::InvalidCredential)?;

	if mode.auth_mode.as_deref() == Some("personalAccessToken")
		|| (mode.auth_mode.is_none() && mode.personal_access_token.is_some())
	{
		parse_pat_source(bytes, false)
	} else {
		parse_shared_codex(bytes).map(|credential| CredentialSource::Oauth(Box::new(credential)))
	}
}

/// Read the usage user identity only for the selected non-FedRAMP credential.
/// This parses an already owned credential; it is not JWT signature verification.
pub(crate) fn usage_user_id(id_token: &str, account_id: &str) -> Option<Zeroizing<String>> {
	let authority = SubjectAuthority::read(id_token).ok()??;

	if authority.chatgpt_account_is_fedramp
		|| authority.chatgpt_account_id.as_deref() != Some(account_id)
	{
		return None;
	}

	authority.user().ok().flatten()
}

/// A workspace can contain multiple users. Compare every available subject claim
/// before importing or replacing a grant, including grants from older Codex versions.
pub(crate) fn credential_user(
	account_id: &str,
	bundle: &CredentialSecretBundle,
) -> Result<Option<Zeroizing<String>>, CredentialImportError> {
	if let Some(user) = bundle.personal_access_token_user_id() {
		return Ok(Some(Zeroizing::new(user.to_owned())));
	}

	let mut user = None;

	for token in [bundle.id_token(), Some(bundle.access_token())].into_iter().flatten() {
		// Versioned imports can supply opaque bearer tokens and a separate expiry.
		// Inspect every JWT-shaped token, including malformed or conflicting claims.
		if token.split('.').take(4).count() != 3 {
			continue;
		}

		let Some(authority) = SubjectAuthority::read(token)? else {
			continue;
		};

		if authority.chatgpt_account_id.as_deref().is_some_and(|value| value != account_id) {
			return Err(CredentialImportError::ProviderMismatch);
		}

		if let Some(subject) = authority.user()? {
			if user.as_ref().is_some_and(|previous| previous != &subject) {
				return Err(CredentialImportError::ProviderMismatch);
			}

			user = Some(subject);
		}
	}

	Ok(user)
}

/// A known user must survive reauthentication, provider rotation and shared-file recovery.
pub(crate) fn matches_credential_user(
	account_id: &str,
	current: &CredentialSecretBundle,
	replacement: &CredentialSecretBundle,
) -> bool {
	match (credential_user(account_id, current), credential_user(account_id, replacement)) {
		(Ok(None), Ok(_)) => true,
		(Ok(Some(current)), Ok(Some(next))) => current == next,
		_ => false,
	}
}

pub(crate) fn parse_shared_codex(
	bytes: &[u8],
) -> Result<ImportedCredential, CredentialImportError> {
	let auth: SharedCodexAuth =
		serde_json::from_slice(bytes).map_err(|_| CredentialImportError::InvalidCredential)?;

	if auth.auth_mode.as_deref().is_some_and(|mode| mode != "chatgpt")
		|| auth.api_key.as_ref().is_some_and(|value| !value.is_empty())
	{
		return Err(CredentialImportError::InvalidCredential);
	}

	import_oauth_grant(auth)
}

pub(crate) fn decode_chatgpt_identity(
	id_token: &str,
) -> Result<DecodedChatgptIdentity, CredentialImportError> {
	validate_token(id_token)?;

	let mut claims: IdentityClaims = decode_claims(id_token)?;
	let mut authority = claims.authority.take().ok_or(CredentialImportError::InvalidCredential)?;
	let provider_account_id =
		authority.chatgpt_account_id.take().ok_or(CredentialImportError::InvalidCredential)?;
	let provider_email = claims.email.take();
	let plan_type = authority.chatgpt_plan_type.take();

	validate_scalar(&provider_account_id, MAX_PROVIDER_ACCOUNT_ID_BYTES)?;

	if let Some(email) = &provider_email {
		validate_scalar(email, MAX_EMAIL_BYTES)?;

		if !email.contains('@') {
			return Err(CredentialImportError::InvalidCredential);
		}
	}
	if let Some(plan_type) = plan_type.as_ref() {
		validate_scalar(plan_type, MAX_PLAN_TYPE_BYTES)?;
	}

	let provider = ProviderIdentity::new(AccountProvider::Chatgpt, provider_account_id)
		.map_err(|_| CredentialImportError::InvalidCredential)?;

	Ok(DecodedChatgptIdentity { provider, provider_email, plan_type })
}

pub(crate) fn decode_expiry_micros(token: &str) -> Result<i64, CredentialImportError> {
	let claims: ExpiryClaims = decode_claims(token)?;

	claims
		.exp
		.checked_mul(1_000_000)
		.filter(|value| *value > 0)
		.ok_or(CredentialImportError::InvalidCredential)
}

fn import_oauth_grant(
	mut auth: SharedCodexAuth,
) -> Result<ImportedCredential, CredentialImportError> {
	let identity = decode_chatgpt_identity(&auth.tokens.id_token)?;

	if identity.provider.account_id() != auth.tokens.account_id {
		return Err(CredentialImportError::ProviderMismatch);
	}

	validate_scalar(&auth.tokens.account_id, MAX_PROVIDER_ACCOUNT_ID_BYTES)?;
	validate_token(&auth.tokens.access_token)?;
	validate_token(&auth.tokens.refresh_token)?;

	let native_login = NativeLogin {
		oauth_provenance: auth.tokens.oauth_provenance.take(),
		login_owner_id: auth.tokens.login_owner_id.take(),
	};

	if !native_login.supported() {
		return Err(CredentialImportError::InvalidCredential);
	}

	let expiry = decode_expiry_micros(&auth.tokens.access_token)?;
	let mut bundle = CredentialSecretBundle::chatgpt(
		mem::take(&mut auth.tokens.access_token),
		mem::take(&mut auth.tokens.refresh_token),
		Some(mem::take(&mut auth.tokens.id_token)),
		identity.plan_type,
		identity.provider_email,
		"bearer".to_owned(),
		expiry,
	)
	.map_err(|_| CredentialImportError::Store)?;

	bundle.native_login = native_login;

	credential_user(identity.provider.account_id(), &bundle)?;

	Ok(ImportedCredential { provider: identity.provider, bundle })
}

fn read_explicit_source(descriptor: &str) -> Result<Zeroizing<Vec<u8>>, CredentialImportError> {
	if descriptor.is_empty() || descriptor.len() > 4_096 || descriptor.chars().any(char::is_control)
	{
		return Err(CredentialImportError::InvalidSource);
	}

	let path = Path::new(descriptor);

	if !path.is_absolute() {
		return Err(CredentialImportError::InvalidSource);
	}

	read_credential_file(path)
}

fn read_credential_file(path: &Path) -> Result<Zeroizing<Vec<u8>>, CredentialImportError> {
	validate_components(path)?;

	let mut options = OpenOptions::new();

	options.read(true).custom_flags(O_CLOEXEC | O_NOFOLLOW);

	let file = options.open(path).map_err(|_| CredentialImportError::Unavailable)?;

	validate_open_file(&file)?;

	read_bounded(file)
}

fn validate_components(path: &Path) -> Result<(), CredentialImportError> {
	let mut current = PathBuf::new();

	for component in path.components() {
		match component {
			Component::RootDir => current.push(component.as_os_str()),
			Component::Normal(value) => current.push(value),
			_ => return Err(CredentialImportError::UnsafeSource),
		}

		let metadata =
			fs::symlink_metadata(&current).map_err(|_| CredentialImportError::Unavailable)?;

		if metadata.file_type().is_symlink() {
			return Err(CredentialImportError::UnsafeSource);
		}
	}

	Ok(())
}

fn validate_open_file(file: &File) -> Result<(), CredentialImportError> {
	let metadata = file.metadata().map_err(|_| CredentialImportError::Unavailable)?;
	// SAFETY: `geteuid` has no arguments and cannot fail.
	let effective_uid = unsafe { libc::geteuid() };

	if !metadata.is_file()
		|| metadata.uid() != effective_uid
		|| metadata.mode() & 0o077 != 0
		|| metadata.len() == 0
		|| metadata.len() > MAX_CREDENTIAL_FILE_BYTES
	{
		return Err(CredentialImportError::UnsafeSource);
	}

	Ok(())
}

fn read_bounded(file: File) -> Result<Zeroizing<Vec<u8>>, CredentialImportError> {
	let mut bytes = Zeroizing::new(Vec::new());
	let mut reader: Take<File> = file.take(MAX_CREDENTIAL_FILE_BYTES + 1);

	reader.read_to_end(&mut bytes).map_err(|_| CredentialImportError::Unavailable)?;

	if bytes.is_empty()
		|| u64::try_from(bytes.len()).ok().is_none_or(|len| len > MAX_CREDENTIAL_FILE_BYTES)
	{
		return Err(CredentialImportError::InvalidCredential);
	}

	Ok(bytes)
}

fn parse_versioned_source(bytes: &[u8]) -> Result<CredentialSource, CredentialImportError> {
	let mode: SourceMode =
		serde_json::from_slice(bytes).map_err(|_| CredentialImportError::InvalidCredential)?;

	if mode.schema.as_deref() == Some("decodex/account-credential-import/2") {
		parse_pat_source(bytes, true)
	} else {
		parse_versioned_import(bytes)
			.map(|credential| CredentialSource::Oauth(Box::new(credential)))
	}
}

fn parse_pat_source(
	bytes: &[u8],
	versioned: bool,
) -> Result<CredentialSource, CredentialImportError> {
	let mut source: PersonalAccessTokenSource =
		serde_json::from_slice(bytes).map_err(|_| CredentialImportError::InvalidCredential)?;

	if source.api_key.is_some()
		|| source.tokens.is_some()
		|| source.agent_identity.is_some()
		|| source.bedrock_api_key.is_some()
		|| source.auth_mode.as_deref().is_some_and(|mode| mode != "personalAccessToken")
		|| if versioned {
			source.schema.as_deref() != Some("decodex/account-credential-import/2")
				|| source.provider.as_deref() != Some("chatgpt")
		} else {
			source.schema.is_some() || source.provider.is_some()
		} {
		return Err(CredentialImportError::InvalidCredential);
	}

	validate_token(&source.personal_access_token)?;

	Ok(CredentialSource::PersonalAccessToken(Zeroizing::new(mem::take(
		&mut source.personal_access_token,
	))))
}

fn parse_versioned_import(bytes: &[u8]) -> Result<ImportedCredential, CredentialImportError> {
	let mut import: VersionedImport =
		serde_json::from_slice(bytes).map_err(|_| CredentialImportError::InvalidCredential)?;

	if import.schema != "decodex/account-credential-import/1" || import.provider != "chatgpt" {
		return Err(CredentialImportError::InvalidCredential);
	}

	validate_scalar(&import.provider_account_id, MAX_PROVIDER_ACCOUNT_ID_BYTES)?;

	if let Some(email) = &import.provider_email {
		validate_scalar(email, MAX_EMAIL_BYTES)?;
	}

	validate_token(&import.access_token)?;
	validate_token(&import.refresh_token)?;

	if let Some(id_token) = import.id_token.as_ref() {
		validate_token(id_token)?;
	}
	if let Some(plan_type) = import.plan_type.as_ref() {
		validate_scalar(plan_type, MAX_PLAN_TYPE_BYTES)?;
	}

	let provider =
		ProviderIdentity::new(AccountProvider::Chatgpt, import.provider_account_id.clone())
			.map_err(|_| CredentialImportError::InvalidCredential)?;
	let bundle = CredentialSecretBundle::chatgpt(
		mem::take(&mut import.access_token),
		mem::take(&mut import.refresh_token),
		import.id_token.take(),
		import.plan_type.take(),
		mem::take(&mut import.provider_email),
		mem::take(&mut import.token_type),
		import.access_token_expires_at_unix_micros,
	)
	.map_err(|_| CredentialImportError::Store)?;

	credential_user(provider.account_id(), &bundle)?;

	Ok(ImportedCredential { provider, bundle })
}

fn decode_claims<T>(token: &str) -> Result<T, CredentialImportError>
where
	T: for<'de> Deserialize<'de>,
{
	let mut components = token.split('.');
	let header = components.next();
	let payload = components.next();
	let signature = components.next();

	if header.is_none_or(str::is_empty)
		|| payload.is_none_or(str::is_empty)
		|| signature.is_none_or(str::is_empty)
		|| components.next().is_some()
	{
		return Err(CredentialImportError::InvalidCredential);
	}

	let payload = payload.expect("JWT payload was checked");
	let decoded = Zeroizing::new(
		if payload.ends_with('=') {
			URL_SAFE.decode(payload)
		} else {
			URL_SAFE_NO_PAD.decode(payload)
		}
		.map_err(|_| CredentialImportError::InvalidCredential)?,
	);

	if decoded.len() > 64 * 1_024 {
		return Err(CredentialImportError::InvalidCredential);
	}

	serde_json::from_slice(&decoded).map_err(|_| CredentialImportError::InvalidCredential)
}

fn validate_token(value: &str) -> Result<(), CredentialImportError> {
	validate_scalar(value, MAX_TOKEN_BYTES)
}

fn validate_scalar(value: &str, maximum: usize) -> Result<(), CredentialImportError> {
	if value.is_empty()
		|| value.len() > maximum
		|| value.trim() != value
		|| value.chars().any(char::is_control)
	{
		Err(CredentialImportError::InvalidCredential)
	} else {
		Ok(())
	}
}

#[cfg(test)]
mod tests {
	use std::{fs, os::unix::fs::PermissionsExt as _};

	use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};

	use crate::account_import::{self, CredentialImportError};

	fn token(claims: serde_json::Value) -> String {
		let payload = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&claims).unwrap());

		format!("header.{payload}.signature")
	}

	fn owner_private_json(value: serde_json::Value) -> (tempfile::TempDir, String) {
		let temp = tempfile::tempdir().unwrap();
		let root = fs::canonicalize(temp.path()).unwrap();
		let path = root.join("auth.json");

		fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();
		fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();

		(temp, path.to_string_lossy().into_owned())
	}

	#[test]
	fn usage_identity_requires_exact_account_and_non_fedramp_user() {
		let mut auth = serde_json::json!({"chatgpt_account_id":"account", "chatgpt_user_id":"user", "user_id":"fallback"});
		let decode = |auth: &serde_json::Value, account: &str| {
			super::usage_user_id(
				&token(serde_json::json!({"https://api.openai.com/auth": auth})),
				account,
			)
		};

		assert_eq!(decode(&auth, "account").as_deref().map(String::as_str), Some("user"));
		assert!(decode(&auth, "other").is_none());

		auth["chatgpt_account_is_fedramp"] = serde_json::json!(true);

		assert!(decode(&auth, "account").is_none());

		auth["chatgpt_account_is_fedramp"] = serde_json::json!(false);
		auth["chatgpt_user_id"] = serde_json::Value::Null;

		assert_eq!(decode(&auth, "account").as_deref().map(String::as_str), Some("fallback"));

		for invalid in [
			serde_json::json!(""),
			serde_json::json!("x".repeat(513)),
			serde_json::json!("user\n"),
			serde_json::json!(42),
		] {
			auth["chatgpt_user_id"] = invalid;

			assert!(decode(&auth, "account").is_none());
		}

		assert!(super::usage_user_id("invalid", "account").is_none());
	}

	#[test]
	fn fresh_chatgpt_identity_is_derived_only_from_bounded_id_token_claims() {
		let identity = account_import::decode_chatgpt_identity(&token(serde_json::json!({
			"email": "fresh@example.test",
			"https://api.openai.com/auth": {
				"chatgpt_account_id": "fresh-provider-account",
				"chatgpt_plan_type": "pro"
			}
		})))
		.unwrap();

		assert_eq!(identity.provider.account_id(), "fresh-provider-account");
		assert_eq!(identity.provider_email.as_deref(), Some("fresh@example.test"));
		assert_eq!(identity.plan_type.as_deref(), Some("pro"));
	}

	#[test]
	fn chatgpt_identity_preserves_missing_email_without_relaxing_account_identity() {
		for email in [None, Some(serde_json::Value::Null)] {
			let mut claims = serde_json::json!({"https://api.openai.com/auth":{"chatgpt_account_id":"exact-account","chatgpt_plan_type":"pro"}});

			if let Some(email) = email {
				claims["email"] = email;
			}

			let identity = account_import::decode_chatgpt_identity(&token(claims.clone())).unwrap();

			assert!(identity.provider_email.is_none());
			assert_eq!(identity.provider.account_id(), "exact-account");

			claims["https://api.openai.com/auth"]["chatgpt_account_id"] = serde_json::json!("");

			assert!(account_import::decode_chatgpt_identity(&token(claims)).is_err());
		}
	}

	#[test]
	fn missing_or_malformed_fresh_identity_is_ambiguous_input_to_refresh() {
		for token in [
			"not-a-jwt".to_owned(),
			token(serde_json::json!({
				"email": "fresh@example.test",
				"https://api.openai.com/auth": {}
			})),
			token(serde_json::json!({
				"email": "not-an-email",
				"https://api.openai.com/auth": {
					"chatgpt_account_id": "fresh-provider-account"
				}
			})),
		] {
			assert!(matches!(
				account_import::decode_chatgpt_identity(&token),
				Err(CredentialImportError::InvalidCredential)
			));
		}
	}

	#[test]
	fn private_login_source_parses_only_owner_private_auth_json() {
		let account_id = "fresh-provider-account";
		let id_token = token(serde_json::json!({
			"email": "fresh@example.test",
			"https://api.openai.com/auth": {
				"chatgpt_account_id": account_id,
				"chatgpt_plan_type": "pro"
			}
		}));
		let access_token = token(serde_json::json!({"exp": 2_000_000_000_i64}));
		let (_temp, path) = owner_private_json(serde_json::json!({
			"auth_mode": "chatgpt",
			"OPENAI_API_KEY": null,
			"tokens": {
				"id_token": id_token,
				"access_token": access_token,
				"refresh_token": "fresh-refresh",
				"account_id": account_id
			},
			"last_refresh": null
		}));
		let imported = account_import::read_login_credential_file(&path).unwrap();

		assert_eq!(imported.provider.account_id(), account_id);
		assert_eq!(imported.bundle.provider_email(), Some("fresh@example.test"));
		assert_eq!(imported.bundle.plan_type(), Some("pro"));
	}

	#[test]
	fn versioned_imports_allow_opaque_bearers_but_validate_jwt_claims() {
		let id = token(serde_json::json!({
			"https://api.openai.com/auth":{"chatgpt_account_id":"workspace","chatgpt_user_id":"member"}
		}));
		let import = |access: &str| {
			let value = serde_json::json!({
				"schema":"decodex/account-credential-import/1","provider":"chatgpt",
				"provider_account_id":"workspace","id_token":id,"access_token":access,
				"refresh_token":"fixture","token_type":"bearer","access_token_expires_at_unix_micros":4_000_000_000_000_000_i64,
			});

			account_import::parse_versioned_import(&serde_json::to_vec(&value).unwrap())
		};
		let saved = import("synthetic.token").unwrap();
		let replacement = import("rotated").unwrap();

		assert!(account_import::matches_credential_user(
			"workspace",
			&saved.bundle,
			&replacement.bundle
		));
		assert!(import("header.invalid!.signature").is_err());
		assert!(import("header..signature").is_err());
	}

	#[test]
	fn login_and_import_reject_conflicting_workspace_or_user_claims() {
		let id = token(serde_json::json!({
			"https://api.openai.com/auth":{"chatgpt_account_id":"workspace","chatgpt_user_id":"one"}
		}));

		for (workspace, user, valid) in [
			("workspace", "one", true),
			("workspace", "two", false),
			("other", "one", false),
			("workspace", "", false),
		] {
			let access = token(serde_json::json!({
				"exp": 4_000_000_000_i64,
				"https://api.openai.com/auth":{"chatgpt_account_id":workspace,"user_id":user}
			}));
			let auth = serde_json::json!({
				"auth_mode":"chatgpt",
				"tokens":{"id_token":id,"access_token":access,"refresh_token":"fixture","account_id":"workspace"}
			});
			let shared = account_import::parse_shared_codex(&serde_json::to_vec(&auth).unwrap());
			let (_directory, path) = owner_private_json(auth);

			assert_eq!(shared.is_ok(), valid);
			assert_eq!(account_import::read_login_credential_file(&path).is_ok(), valid);

			let import = serde_json::json!({
				"schema":"decodex/account-credential-import/1","provider":"chatgpt",
				"provider_account_id":"workspace","id_token":id,"access_token":access,
				"refresh_token":"fixture","token_type":"bearer","access_token_expires_at_unix_micros":4_000_000_000_000_000_i64,
			});

			assert_eq!(
				account_import::parse_versioned_import(&serde_json::to_vec(&import).unwrap())
					.is_ok(),
				valid
			);
		}
	}

	#[test]
	fn native_login_keeps_only_the_chatgpt_grant_and_checks_its_refresh_authority() {
		let mut native = serde_json::json!({
			"auth_mode": "chatgpt",
			"OPENAI_API_KEY": "synthetic-api-key",
			"tokens": {
				"id_token": token(serde_json::json!({"https://api.openai.com/auth": {"chatgpt_account_id": "workspace"}})),
				"access_token": token(serde_json::json!({"exp": 2_000_000_000_i64})),
				"refresh_token": "synthetic-refresh",
				"account_id": "workspace",
				"login_owner_id": "native-grant",
				"oauth_provenance": {
					"issuer": "https://auth.openai.com",
					"client_id": decodex_account_login::OAUTH_CLIENT_ID,
				}
			},
			"last_refresh": "2026-12-01T12:00:00Z"
		});
		let (_temp, path) = owner_private_json(native.clone());
		let imported = account_import::read_login_credential_file(&path).unwrap();

		assert_eq!(imported.provider.account_id(), "workspace");
		assert_eq!(imported.bundle.refresh_token(), Some("synthetic-refresh"));
		assert!(!imported.bundle.is_personal_access_token());
		assert_eq!(imported.bundle.native_login.login_owner_id.as_deref(), Some("native-grant"));
		assert!(
			account_import::parse_shared_codex_source(&serde_json::to_vec(&native).unwrap())
				.is_err()
		);

		native["OPENAI_API_KEY"] = serde_json::Value::Null;

		let (_temp, path) = owner_private_json(native.clone());

		assert!(account_import::read_login_credential_file(&path).is_ok());

		let shared =
			account_import::parse_shared_codex(&serde_json::to_vec(&native).unwrap()).unwrap();

		assert!(shared.bundle.native_login == imported.bundle.native_login);

		for (pointer, value) in [
			("/auth_mode", "unexpected"),
			("/tokens/oauth_provenance/issuer", "unexpected"),
			("/tokens/oauth_provenance/client_id", "unexpected"),
			("/tokens/login_owner_id", ""),
			("/tokens/login_owner_id", "owner\nother"),
			("/tokens/account_id", "unexpected"),
		] {
			let mut invalid = native.clone();

			*invalid.pointer_mut(pointer).unwrap() = value.into();

			assert!(
				account_import::parse_shared_codex(&serde_json::to_vec(&invalid).unwrap()).is_err(),
				"{pointer}"
			);

			let (_temp, path) = owner_private_json(invalid);

			assert!(account_import::read_login_credential_file(&path).is_err(), "{pointer}");
		}

		native["personal_access_token"] = "synthetic-pat".into();

		let (_temp, path) = owner_private_json(native);

		assert!(account_import::read_login_credential_file(&path).is_err());
	}

	#[test]
	fn private_login_source_rejects_relative_public_or_wrong_shape_inputs() {
		assert!(matches!(
			account_import::read_login_credential_file("auth.json"),
			Err(CredentialImportError::InvalidSource)
		));

		let (_temp, path) = owner_private_json(serde_json::json!({
			"schema": "decodex/account-credential-import/1",
			"provider": "chatgpt"
		}));

		assert!(matches!(
			account_import::read_login_credential_file(&path),
			Err(CredentialImportError::InvalidCredential)
		));

		fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();

		assert!(matches!(
			account_import::read_login_credential_file(&path),
			Err(CredentialImportError::UnsafeSource)
		));
	}

	#[test]
	fn native_and_versioned_pat_files_require_identity_hydration() {
		let native = serde_json::json!({"auth_mode":"personalAccessToken","OPENAI_API_KEY":null,"personal_access_token":"synthetic-pat"});
		let (_temp, path) = owner_private_json(native.clone());

		assert!(account_import::read_login_credential_file(&path).is_err());

		let super::CredentialSource::PersonalAccessToken(token) =
			account_import::parse_shared_codex_source(&serde_json::to_vec(&native).unwrap())
				.unwrap()
		else {
			panic!("expected PAT source")
		};

		assert_eq!(token.as_str(), "synthetic-pat");

		let (_temp, path) = owner_private_json(
			serde_json::json!({"schema":"decodex/account-credential-import/2","provider":"chatgpt","personal_access_token":"synthetic-pat"}),
		);

		assert!(matches!(
			super::read_explicit_credential_file(&path),
			Ok(super::CredentialSource::PersonalAccessToken(_))
		));

		for (field, value) in [
			("OPENAI_API_KEY", serde_json::json!("unexpected-key")),
			("tokens", serde_json::json!({"access_token":"mixed"})),
			("agent_identity", serde_json::json!("mixed")),
			("bedrock_api_key", serde_json::json!({"api_key":"mixed"})),
			("personal_access_token", serde_json::json!("\ninvalid")),
		] {
			let mut invalid = native.clone();

			invalid[field] = value;

			assert!(
				super::parse_shared_codex_source(&serde_json::to_vec(&invalid).unwrap()).is_err(),
				"{field}"
			);
		}
	}
}
