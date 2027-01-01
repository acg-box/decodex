//! The component store owns local RAGFlow credentials. Only the connection reference,
//! approved namespace and learning preference are sent to the service.
use nsh_core::prelude::{
	self, Accessible as _, AnyElement, Element as _, FluentBuilder as _, IntoElement as _, Memo,
	ParentElement as _, Prop, Signal, Stored, Styled as _, View,
};

use crate::{
	motion,
	settings::{
		self, Client, Request, agents,
		components::{self, CHECKING, Checks},
	},
};
use decodex_components::{
	ComponentStore,
	ragflow::{Action, Installation, MemorySetup, ModelEndpoint, Models},
};
use decodex_protocol::{
	AssistantCommand, AssistantSettings, ClientProfile, MemoryImportStatus, ProfileKind,
	RagflowConnection,
};

type Assistant = (String, AssistantSettings, Option<MemoryImportStatus>);

/// Keep credentials out of the reactive model summary and the editor defaults.
#[derive(Clone)]
struct Summary {
	base: String,
	extraction: String,
	embedding: String,
	key_saved: bool,
}
impl Summary {
	fn rows(&self) -> View {
		let key = if self.key_saved { "Saved" } else { "Not set" };

		prelude::view().min_w_0().children(
			[
				("Base URL", self.base.as_str()),
				("Extraction model", self.extraction.as_str()),
				("Embedding model", self.embedding.as_str()),
				("API key", key),
			]
			.map(|(label, value)| {
				prelude::view()
					.flex_row()
					.items_center()
					.min_h(prelude::px(26.))
					.py(prelude::px(3.))
					.child(settings::note(label).w(prelude::px(120.)).flex_none())
					.child(settings::body(value).flex_1().min_w_0().truncate().selectable(true))
			}),
		)
	}
}

impl From<Models> for Summary {
	fn from(models: Models) -> Self {
		Self {
			base: models.extraction.base_url,
			extraction: models.extraction.model,
			embedding: models.embedding.model,
			key_saved: !models.extraction.api_key.is_empty(),
		}
	}
}

#[derive(Clone)]
struct Status {
	url: String,
	installed: bool,
	running: bool,
	version: String,
	models: Option<Summary>,
	memory: Option<MemorySetup>,
}
impl Status {
	fn inspect(item: Installation) -> Self {
		Self {
			running: item.is_running(),
			installed: item.installed,
			url: item.url,
			version: item.version,
			models: item.models.map(Summary::from),
			memory: item.memory,
		}
	}

	fn detail(&self, assistant: Option<&Assistant>) -> String {
		let version = components::version(&self.version);
		// The version endpoint says nothing about search or the last import.
		let status = match (&self.memory, assistant) {
			_ if !self.running => "Service unavailable",
			(_, None) => "Assistant not set up",
			(None, _) => "Memory setup incomplete",
			(Some(target), Some((_, settings, import))) => {
				let current = settings.ragflow.as_ref();
				let expected = connection(target, current);

				match import {
					_ if current != Some(&expected) => "Memory not connected",
					_ if !expected.ingest_chats => return version,
					Some(MemoryImportStatus::Queued) => "Import queued, search unconfirmed",
					Some(MemoryImportStatus::Unavailable) => "Last import unconfirmed",
					Some(MemoryImportStatus::Unknown) => "Last import status unknown",
					None => return version,
				}
			},
		};

		format!("{version} ({status})")
	}
}

#[derive(Clone, Copy)]
struct Fields {
	base: Signal<String>,
	key: Signal<String>,
	extraction: Signal<String>,
	embedding: Signal<String>,
}
impl Fields {
	fn new() -> Self {
		Self {
			base: prelude::signal(String::new()),
			key: prelude::signal(String::new()),
			extraction: prelude::signal(String::new()),
			embedding: prelude::signal(String::new()),
		}
	}

	fn reset(self, status: &Status) {
		let saved = status.models.as_ref();

		self.base.set(saved.map(|s| s.base.clone()).unwrap_or_default());
		self.key.set(String::new());
		self.extraction.set(saved.map(|s| s.extraction.clone()).unwrap_or_default());
		self.embedding.set(saved.map(|s| s.embedding.clone()).unwrap_or_default());
	}

	fn models(self) -> Models {
		let endpoint = |value: Signal<String>| ModelEndpoint {
			base_url: self.base.get_untracked().trim().into(),
			model: value.get_untracked().trim().into(),
			api_key: self.key.get_untracked().trim().into(),
		};

		Models { extraction: endpoint(self.extraction), embedding: endpoint(self.embedding) }
	}
}

#[derive(Clone, Copy)]
struct Editor {
	client: Client,
	current: Request<Option<Status>>,
	setup: Stored<Option<(ClientProfile, String)>>,
	fields: Fields,
	expanded: Signal<bool>,
	editing: Signal<bool>,
	confirm: Signal<Option<MemorySetup>>,
	assistant: Memo<Option<Assistant>>,
}
impl Editor {
	fn load(self, operation: Operation) {
		let Some(profile) = self.client.profile.get().filter(|p| p.kind() == ProfileKind::Local)
		else {
			self.current.error.set(Some("Connect to the local service to manage RAGFlow.".into()));

			return;
		};
		let owner = self.client.snapshot.with_untracked(|s| s.as_ref()?.assistant.agent_id.clone());
		let prior =
			self.client.snapshot.with_untracked(|s| s.as_ref()?.assistant.settings.ragflow.clone());
		let install = matches!(operation, Operation::Apply(Action::Install));

		if install && owner.is_none() {
			let id = agents::create_assistant(self.client);

			self.setup.replace(Some((profile, id)));

			return;
		}

		let message = match &operation {
			Operation::Inspect => CHECKING,
			Operation::Apply(Action::Uninstall) => "Stopping RAGFlow and keeping the saved data…",
			Operation::Apply(_) => "Preparing RAGFlow…",
			Operation::Save(models) => {
				if let Err(error) = models.validate() {
					self.current.error.set(Some(error));

					return;
				}
				"Verifying models and configuring Memory…"
			},
			Operation::Reset(_) => "Resetting Assistant Memory…",
		};
		let configure = matches!(
			operation,
			Operation::Save(_)
				| Operation::Reset(_)
				| Operation::Apply(Action::Install | Action::Uninstall)
		);
		let namespace = format!("{}:assistant", profile.expected_server_id().as_str());

		self.confirm.set(None);

		self.current.run(message, async move {
			let status = settings::worker(move || apply(operation, &namespace)).await?;

			if self.client.profile.get().as_ref() != Some(&profile) {
				return Err("The local profile changed. Check RAGFlow status again.".into());
			}
			if configure {
				self.editing.set(false);
				self.fields.key.set(String::new());

				if install
					&& let Some(item) =
						status.as_ref().filter(|s| s.installed && s.running && s.models.is_none())
				{
					self.fields.reset(item);
					self.editing.set(true);
				}

				if let Some(owner) = owner {
					self.sync(&profile, &owner, status.as_ref(), prior);
				}
			}

			Ok(status)
		});
	}

	fn sync(
		self,
		profile: &ClientProfile,
		owner: &str,
		status: Option<&Status>,
		prior: Option<RagflowConnection>,
	) {
		if self.client.profile.get().as_ref() != Some(profile) {
			return;
		}

		let Some(snapshot) = self.client.snapshot.get_untracked() else {
			return;
		};
		let mut settings = snapshot.assistant.settings.clone();

		if settings.ragflow != prior || snapshot.assistant.agent_id.as_deref() != Some(owner) {
			self.client
				.error("Assistant settings changed. Check the current Memory connection.".into());

			return;
		}

		let Some(status) = status else {
			return;
		};

		if prior.as_ref().is_some_and(|c| c.url != status.url) {
			return;
		}

		let next = if status.installed {
			let Some(target) = &status.memory else {
				return;
			};

			Some(connection(target, prior.as_ref()))
		} else {
			None
		};

		if next != prior {
			settings.ragflow = next;

			agents::manage(self.client, owner, AssistantCommand::Configure { settings });
		}
	}

	fn heading(self, progress: components::Status) -> View {
		let installed = prelude::computed(move || {
			self.current
				.data
				.with(|data| data.as_ref().map(|s| s.as_ref().is_some_and(|s| s.installed)))
		});
		let detail = move || {
			self.current.data.with(|data| match data {
				None => String::new(),
				Some(Some(s)) if s.installed => self.assistant.with(|a| s.detail(a.as_ref())),
				Some(_) => "Not installed".into(),
			})
		};

		components::header("RAGFlow", detail, Some(progress), self.expanded, move || {
			(installed.get() == Some(false)).then(|| {
				settings::action("Install", move || {
					self.expanded.set(true);
					self.load(Operation::Apply(Action::Install));
				})
				.disabled(move || {
					self.current.active() || self.client.busy.get() || !self.client.connected.get()
				})
			})
		})
	}

	fn contents(self) -> View {
		let Some(state) = self.current.data.get() else { return prelude::view() };
		let installed = state.filter(|s| s.installed);
		let assistant = self.assistant.get();
		let busy = self.current.active() || self.client.busy.get() || !self.client.connected.get();
		let mut content = prelude::view();
		let Some(status) = installed else {
			return content.child(settings::note("Optional Assistant Memory requires Docker Compose and a running Docker-compatible engine. Setup creates a private account and keeps the service on this Mac.").py(prelude::px(8.)));
		};

		if !status.running {
			content = content.child(
				settings::note("Start Docker, then choose Update to restart RAGFlow.")
					.py(prelude::px(8.)),
			);
		} else if let Some((owner, settings, import)) = assistant {
			if self.editing.get() {
				content = content.child(self.form(busy));
			} else {
				let source = status.clone();
				let button = settings::action(
					if status.models.is_some() { "Edit" } else { "Set up models" },
					move || {
						self.current.error.set(None);
						self.fields.reset(&source);
						self.editing.set(true);
					},
				)
				.disabled(busy);

				if let Some(summary) = &status.models {
					content = content
						.child(summary.rows())
						.child(settings::actions().justify_end().child(button));
				} else {
					content = content.child(settings::row(
						"Models",
						"Set up the models for Assistant Memory.",
						button,
					));
				}
				if let Some(memory) = &status.memory {
					content = content
						.child(self.connection_controls(owner, settings, import, memory, busy));
				} else if status.models.is_some() {
					content = content.child(settings::note(
						"Edit and save the model settings to finish Memory setup.",
					));
				}
			}
		} else {
			content = content.child(agents::setup(self.client));
		}
		if !self.editing.get() && self.confirm.get().is_none() {
			content = content.child(settings::row(
				"Installation",
				"Uninstall stops RAGFlow and keeps its local data.",
				settings::actions()
					.child(
						settings::action("Update", move || {
							self.load(Operation::Apply(Action::Update))
						})
						.disabled(busy),
					)
					.child(
						settings::action("Uninstall", move || {
							self.load(Operation::Apply(Action::Uninstall))
						})
						.disabled(busy),
					),
			));
		}

		content
	}

	fn connection_controls(
		self,
		id: String,
		mut settings: AssistantSettings,
		import: Option<MemoryImportStatus>,
		target: &MemorySetup,
		busy: bool,
	) -> View {
		let expected = connection(target, settings.ragflow.as_ref());

		if settings.ragflow.as_ref() != Some(&expected) {
			if settings.ragflow.as_ref().is_some_and(|c| c.url != expected.url) {
				return prelude::view().child(settings::note(
					"Assistant uses a different Memory service. Its connection is unchanged.",
				));
			}

			settings.ragflow = Some(expected);

			return settings::row(
				"Assistant Memory",
				"Connect this Memory to Assistant. New connections learn from completed Assistant chats.",
				settings::action("Connect", move || {
					agents::manage(
						self.client,
						&id,
						AssistantCommand::Configure { settings: settings.clone() },
					)
				})
				.disabled(busy),
			);
		}

		let mut detail =
			"Send completed Assistant conversations to this Memory for extraction.".to_owned();

		if expected.ingest_chats {
			detail.push_str(match import {
				Some(MemoryImportStatus::Queued) =>
					" The last import was queued. Search availability is unconfirmed.",
				Some(MemoryImportStatus::Unavailable) =>
					" The last import could not be confirmed. Check the connection.",
				Some(MemoryImportStatus::Unknown) => " The last import status is unknown.",
				None => "",
			});
		}

		let mut v = prelude::view().child(settings::toggle(
			"Automatic learning",
			detail,
			expected.ingest_chats,
			!busy,
			move |on| {
				let mut settings = settings.clone();

				if let Some(connection) = &mut settings.ragflow {
					connection.ingest_chats = on;
				}

				agents::manage(self.client, &id, AssistantCommand::Configure { settings });
			},
		));
		let target = target.clone();

		if self.confirm.get().as_ref() == Some(&target) {
			let reset = settings::action("Reset Memory", move || {
				self.load(Operation::Reset(target.clone()))
			});

			v = v.child(settings::row(
				"Reset Memory?",
				"This permanently clears saved Assistant Memory. Chat history, model settings and automatic learning stay unchanged.",
				settings::actions()
					.child(settings::action("Cancel", move || self.confirm.set(None)))
					.child(reset.disabled(busy)),
			));
		} else {
			v = v.child(settings::row(
				"Saved Memory",
				"",
				settings::action("Reset Memory…", move || self.confirm.set(Some(target.clone())))
					.disabled(busy),
			));
		}

		v
	}

	fn form(self, busy: bool) -> View {
		let fields = self.fields;
		let inputs = [
			[("Base URL", fields.base, false), ("API key (optional)", fields.key, true)],
			[
				("Extraction model", fields.extraction, false),
				("Embedding model", fields.embedding, false),
			],
		];
		let cancel = settings::action("Cancel", move || {
			self.current.error.set(None);
			fields.key.set(String::new());
			self.editing.set(false);
		})
		.disabled(busy);
		let save = settings::action("Save", move || self.load(Operation::Save(fields.models())))
			.disabled(Prop::bind(move || {
				busy || [fields.base, fields.extraction, fields.embedding]
					.iter()
					.any(|field| field.with(|value| value.trim().is_empty()))
			}));
		let field = |(name, value, secret): (&'static str, Signal<String>, bool)| {
			let input = nsh_base::input()
				.label(name)
				.masked(secret)
				.value(move || value.get())
				.on_change(move |text: &str| {
					value.set(text.to_owned());
					self.current.error.set(None);
				})
				.readonly(busy)
				.auto_correct(false)
				.text_color(|| prelude::rgb(super::ink()))
				.text_size(prelude::px(12.5))
				.h(prelude::px(28.))
				.px(prelude::px(8.))
				.bg(prelude::rgba(super::tint()))
				.rounded(prelude::px(6.));

			prelude::view()
				.flex_1()
				.min_w(prelude::px(148.))
				.gap(prelude::px(3.))
				.child(settings::body(name))
				.child(input)
		};
		let saved = self.current.data.with(|current| {
			current.as_ref().and_then(Option::as_ref).is_some_and(|s| s.models.is_some())
		});
		let rows = inputs.map(|pair| {
			prelude::view().flex_row().flex_wrap().gap(prelude::px(12.)).children(pair.map(field))
		});
		let help = settings::note(
			"Save verifies both models without sending your chats. New Memory connections learn from completed Assistant conversations.",
		);

		prelude::view()
			.gap(prelude::px(8.))
			.py(prelude::px(8.))
			.child(settings::note("Both models use the same OpenAI-compatible API connection."))
			.children(rows)
			.when(saved, |v| {
				v.child(settings::note(
					"A blank key keeps the saved key only for an unchanged URL.",
				))
			})
			.child(settings::note(
				"The extraction model saves facts. The embedding model makes them searchable.",
			))
			.child(help)
			.child(settings::actions().justify_end().child(cancel).child(save))
	}
}

enum Operation {
	Inspect,
	Apply(Action),
	Save(Models),
	Reset(MemorySetup),
}

pub(super) fn panel(client: Client, checks: &mut Checks) -> AnyElement {
	let editor = Editor {
		client,
		current: Request::new(),
		setup: prelude::stored(None),
		fields: Fields::new(),
		expanded: prelude::signal(false),
		editing: prelude::signal(false),
		confirm: prelude::signal(None),
		// Receiving a new turn for an unrelated Agent must not remount a focused model input.
		assistant: prelude::computed(move || {
			let state = client.snapshot.get()?;

			Some((
				state.assistant.agent_id.clone()?,
				state.assistant.settings.clone(),
				state.assistant.memory_status,
			))
		}),
	};
	let binding = prelude::computed(move || {
		let snapshot = client.snapshot.get()?;

		if !client.connected.get() {
			return None;
		}

		Some((
			client.profile.get()?.expected_server_id().clone(),
			snapshot.assistant.agent_id.clone(),
		))
	});

	prelude::effect(move || {
		let source = binding.get();
		let pending = editor.setup.replace(None);

		editor.fields.key.set(String::new());
		editor.editing.set(false);
		editor.confirm.set(None);
		editor.current.data.set(None);

		if let Some((_, owner)) = source {
			// Continue only the requested install, after the service confirms this identity.
			let setup = pending.is_some_and(|(profile, id)| {
				client.profile.get().as_ref() == Some(&profile) && owner.as_ref() == Some(&id)
			});

			editor.load(if setup { Operation::Apply(Action::Install) } else { Operation::Inspect });
		}
	});

	// Refreshing the list must not interrupt setup, confirmation or a model edit.
	let progress = checks.register(
		editor.current,
		move || {
			binding.get().is_some()
				&& !editor.editing.get()
				&& editor.confirm.with(Option::is_none)
				&& !client.busy.get()
		},
		move || {
			if editor.setup.with(|pending| pending.is_none()) {
				editor.load(Operation::Inspect);
			}
		},
	);

	prelude::view()
		.child(editor.heading(progress))
		.child(motion::disclosure(
			prelude::computed(move || editor.expanded.get()),
			None,
			move || {
				prelude::view()
					.pl(prelude::px(18.))
					.pb(prelude::px(6.))
					.child(prelude::dynamic(move || editor.contents()))
			},
		))
		.into_element()
}

fn apply(operation: Operation, namespace: &str) -> Result<Option<Status>, String> {
	let store = ComponentStore::for_user()?;
	let item = match operation {
		Operation::Inspect => store.ragflow_installation()?,
		Operation::Apply(action) => store.apply_ragflow(action, namespace, |_| {})?,
		Operation::Reset(target) => Some(store.reset_ragflow_memory(&target, namespace)?),
		Operation::Save(mut models) => {
			if models.extraction.api_key.is_empty()
				&& let Some(saved) = store.ragflow_installation()?.and_then(|item| item.models)
			{
				retain_key(&mut models, saved.extraction);
			}

			Some(store.configure_ragflow_models(models, namespace)?)
		},
	};

	Ok(item.map(Status::inspect))
}

fn retain_key(models: &mut Models, saved: ModelEndpoint) {
	if models.extraction.api_key.is_empty()
		&& models.embedding.api_key.is_empty()
		&& models.extraction.base_url == saved.base_url
		&& models.embedding.base_url == saved.base_url
	{
		models.extraction.api_key.clone_from(&saved.api_key);

		models.embedding.api_key = saved.api_key;
	}
}

fn connection(target: &MemorySetup, previous: Option<&RagflowConnection>) -> RagflowConnection {
	let previous =
		previous.filter(|p| p.url == target.url && p.credential_id == target.credential_id);

	RagflowConnection {
		url: target.url.clone(),
		credential_id: target.credential_id.clone(),
		user_id: target.user_id.clone(),
		memory_id: Some(target.memory_id.clone()),
		dataset_ids: previous.map(|p| p.dataset_ids.clone()).unwrap_or_default(),
		ingest_chats: previous.is_none_or(|p| p.ingest_chats),
	}
}

#[cfg(test)]
mod tests {
	use crate::{
		client::tests,
		settings::memory::{
			self, AssistantSettings, Fields, MemoryImportStatus, MemorySetup, ModelEndpoint,
			Models, Status, Summary,
		},
	};

	#[test]
	fn the_heading_only_reports_imports_for_the_current_learning_connection() {
		let target = MemorySetup {
			url: "http://localhost:4040".into(),
			credential_id: "local".into(),
			user_id: "owner".into(),
			memory_id: "current".into(),
		};
		let settings = AssistantSettings {
			ragflow: Some(memory::connection(&target, None)),
			..Default::default()
		};
		let mut assistant = ("owner".into(), settings, None);
		let mut status = Status {
			url: target.url.clone(),
			installed: true,
			running: true,
			version: "1.0.0".into(),
			models: Some(Models::default().into()),
			memory: Some(target),
		};

		assert_eq!(status.detail(Some(&assistant)), "v1.0.0");

		for (import, label) in [
			(MemoryImportStatus::Queued, "Import queued, search unconfirmed"),
			(MemoryImportStatus::Unavailable, "Last import unconfirmed"),
			(MemoryImportStatus::Unknown, "Last import status unknown"),
		] {
			assistant.2 = Some(import);

			assert_eq!(status.detail(Some(&assistant)), format!("v1.0.0 ({label})"));
		}

		assistant.1.ragflow.as_mut().expect("saved connection").ingest_chats = false;

		assert_eq!(status.detail(Some(&assistant)), "v1.0.0");

		status.memory.as_mut().expect("local Memory").memory_id = "new".into();

		assert_eq!(status.detail(Some(&assistant)), "v1.0.0 (Memory not connected)");

		status.memory = None;

		assert_eq!(status.detail(Some(&assistant)), "v1.0.0 (Memory setup incomplete)");
		assert_eq!(status.detail(None), "v1.0.0 (Assistant not set up)");

		status.running = false;

		assert_eq!(status.detail(Some(&assistant)), "v1.0.0 (Service unavailable)");
	}

	#[test]
	fn a_saved_model_summary_shows_only_key_status_and_never_prefills_the_editor() {
		tests::run(|_| {
			let fields = Fields::new();

			for key in ["fixture", ""] {
				let endpoint = |name: &str| ModelEndpoint {
					base_url: "http://localhost:4040".into(),
					api_key: key.into(),
					model: name.into(),
				};
				let models = Summary::from(Models {
					extraction: endpoint("extraction"),
					embedding: endpoint("embedding"),
				});

				assert_eq!(models.key_saved, !key.is_empty());

				let status = Status {
					url: "http://localhost:4321".into(),
					installed: true,
					running: true,
					version: "example".into(),
					models: Some(models),
					memory: None,
				};

				fields.key.set("unsaved".into());
				fields.reset(&status);

				let draft = fields.models();

				assert!(draft.extraction.api_key.is_empty() && draft.embedding.api_key.is_empty());
				assert_eq!(draft.extraction.model, "extraction");
				assert_eq!(draft.embedding.model, "embedding");
				assert_eq!(draft.extraction.base_url, draft.embedding.base_url);
			}
		});
	}

	#[test]
	fn model_key_stays_on_the_saved_endpoint() {
		let saved = ModelEndpoint {
			base_url: "https://models.example.test/v1".into(),
			api_key: "fixture".into(),
			..Default::default()
		};
		let mut models = Models::default();

		models.extraction.base_url.clone_from(&saved.base_url);

		models.embedding.base_url = "https://other.example.test/v1".into();

		memory::retain_key(&mut models, saved.clone());

		assert!(models.extraction.api_key.is_empty() && models.embedding.api_key.is_empty());

		models.embedding.base_url.clone_from(&saved.base_url);

		memory::retain_key(&mut models, saved);

		assert_eq!(models.extraction.api_key, "fixture");
		assert_eq!(models.embedding.api_key, "fixture");
	}

	#[test]
	fn reset_retains_the_owners_learning_choice_and_dataset_scope() {
		let mut setup = MemorySetup {
			url: "http://localhost:4040".into(),
			credential_id: "local".into(),
			user_id: "owner".into(),
			memory_id: "old".into(),
		};
		let mut saved = memory::connection(&setup, None);

		assert!(saved.ingest_chats);

		saved.ingest_chats = false;

		saved.dataset_ids.push("one".into());

		setup.memory_id = "fresh".into();

		let reset = memory::connection(&setup, Some(&saved));

		assert_eq!(reset.memory_id.as_deref(), Some("fresh"));
		assert_eq!(reset.dataset_ids, saved.dataset_ids);
		assert!(!reset.ingest_chats);
	}
}
