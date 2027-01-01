pub(crate) const PRESETS: [(&str, &str, &Palette, &Palette); 14] = [
	("decodex", "Decodex", &DECODEX_DARK, &DECODEX_LIGHT),
	("one-dark", "Atom One", &ONE_DARK, &ONE_LIGHT),
	("ayu-dark", "Ayu", &AYU_DARK, &AYU_LIGHT),
	("catppuccin-mocha", "Catppuccin", &CATPPUCCIN_MOCHA, &CATPPUCCIN_LATTE),
	("dracula", "Dracula", &DRACULA, &ALUCARD),
	("everforest", "Everforest", &EVERFOREST, &EVERFOREST_LIGHT),
	("github-dark", "GitHub", &GITHUB_DARK, &GITHUB_LIGHT),
	("gruvbox-dark", "Gruvbox", &GRUVBOX_DARK, &GRUVBOX_LIGHT),
	("kanagawa", "Kanagawa", &KANAGAWA, &KANAGAWA_LOTUS),
	("nightfox", "Nightfox", &NIGHTFOX, &DAYFOX),
	("nord", "Nord", &NORD, &NORD_LIGHT),
	("rose-pine", "Rosé Pine", &ROSE_PINE, &ROSE_PINE_DAWN),
	("solarized-dark", "Solarized", &SOLARIZED_DARK, &SOLARIZED_LIGHT),
	("tokyo-night", "Tokyo Night", &TOKYO_NIGHT, &TOKYO_DAY),
];

const DECODEX_DARK: Palette = Palette {
	canvas: 0x141a24,
	shell_material: 0x181e29f8,
	content_material: 0x202733f0,
	agent_sidebar_material: 0x19212df0,
	agent_chat_overlay: 0x202733db,
	sidebar_material: 0x151c27f8,
	surface_raised_material: 0x272f3ea0,
	composer_material: 0x2a3342f8,
	message_material: message_material(0x3a4452),
	surface_overlay_material: 0x2b3443fa,
	surface_hover: 0x333c4d,
	selection_fill: 0x2e4568e8,
	selection_hover: 0x39567aed,
	selection_border: 0x85aff780,
	control_selected_fill: 0x9faec638,
	control_selected_hover: 0xaabbd24a,
	control_selected_border: 0xb1c2db40,
	line_strong: 0x47556c,
	text: 0xdee2ea,
	text_body: 0xc7ceda,
	text_muted: 0xa7b1c0,
	accent: 0x89b2f7,
	primary_fill: 0x426fbf,
	control_active_fill: 0x54698e,
	on_primary: 0xffffff,
	blue: 0x89b2f7,
	green: 0xa0baa9,
	amber: 0xd4b58a,
	error: 0xe19fa4,
	status_info: 0x9eb8df,
	status_success: 0x9bc7ab,
	status_warning: 0xd6b99a,
	status_error: 0xe19fa4,
	navigation_bases: [
		0x91afd4, 0x83b8b1, 0xadb994, 0xc3ac7e, 0xc19683, 0xbf9aa9, 0xac9ac8, 0x9fabbc,
	],
	mascot_bases: [
		0x89a6ca, 0xa89bc7, 0x7da1dc, 0xc89c8d, 0xc2ad8e, 0xbdc3cd, 0xc69aac, 0x969fcb, 0x95b3d4,
		0x98a8bd, 0xd2939b, 0x7e94ba,
	],
};
// The desktop light palette preserves the original ink, surface hierarchy and identity slots.
const DECODEX_LIGHT: Palette = Palette {
	canvas: 0xf5f6f9,
	shell_material: 0xeef1f659,
	content_material: 0xfafbfc78,
	agent_sidebar_material: 0xf0f2f658,
	agent_chat_overlay: 0xf0f2f60e,
	sidebar_material: 0xeef1f684,
	surface_raised_material: 0xf0f2f646,
	composer_material: 0xffffff88,
	message_material: message_material(0xdbdfe6),
	surface_overlay_material: 0xffffff70,
	surface_hover: 0xe0e6f0,
	selection_fill: 0x2e63c224,
	selection_hover: 0x2e63c230,
	selection_border: 0x2e63c288,
	control_selected_fill: 0x252c3918,
	control_selected_hover: 0x252c3930,
	control_selected_border: 0x252c390c,
	line_strong: 0xb7c2d2,
	text: 0x252c39,
	text_body: 0x45536a,
	text_muted: 0x556378,
	accent: 0x2b5eb8,
	primary_fill: 0x4766b8,
	control_active_fill: 0x526ca6,
	on_primary: 0xffffff,
	blue: 0x2b5eb8,
	green: 0x3c6b51,
	amber: 0x875720,
	error: 0xae3843,
	status_info: 0x2d62a6,
	status_success: 0x2b6e4f,
	status_warning: 0x86581a,
	status_error: 0xae3843,
	navigation_bases: [
		0x4a6c92, 0x4f7c78, 0x64764b, 0x8c7243, 0x956b57, 0x946b80, 0x776294, 0x626f85,
	],
	mascot_bases: [
		0x617590, 0x736e8e, 0x59729a, 0x866f6b, 0x83796c, 0x808691, 0x856e7e, 0x687190, 0x687d96,
		0x6a7688, 0x8c6973, 0x5a6a86,
	],
};
// Palette sources; material alpha and semantic role assignment are Decodex-specific.
// https://github.com/folke/tokyonight.nvim/blob/main/extras/lua/tokyonight_night.lua
const TOKYO_NIGHT: Palette = Palette::from_colors(
	[0x1a1b26, 0x16161e, 0x292e42, 0x292e42],
	[0xc0caf5, 0xa9b1d6, 0x414868],
	[0xbb9af7, 0x7aa2f7, 0x9ece6a, 0xe0af68, 0xf7768e],
);
// https://github.com/EdenEast/nightfox.nvim/blob/main/lua/nightfox/palette/nightfox.lua
const NIGHTFOX: Palette = Palette::from_colors(
	[0x192330, 0x131a24, 0x212e3f, 0x263243],
	[0xcdcecf, 0xaeafb0, 0x39506d],
	[0x719cd6, 0x719cd6, 0x81b29a, 0xdbc074, 0xc94f6d],
);
// https://github.com/catppuccin/palette/blob/main/palette.json (Mocha)
const CATPPUCCIN_MOCHA: Palette = Palette::from_colors(
	[0x1e1e2e, 0x181825, 0x313244, 0x313244],
	[0xcdd6f4, 0xa6adc8, 0x45475a],
	[0xcba6f7, 0x89b4fa, 0xa6e3a1, 0xf9e2af, 0xf38ba8],
);
// https://github.com/dracula/dracula-theme#color-palette-oss
const DRACULA: Palette = Palette::from_colors(
	[0x282a36, 0x21222c, 0x44475a, 0x44475a],
	[0xf8f8f2, 0xbfc1d6, 0x6272a4],
	[0xbd93f9, 0x8be9fd, 0x50fa7b, 0xf1fa8c, 0xff5555],
);
// https://github.com/nordtheme/nord/blob/develop/src/nord.css
const NORD: Palette = Palette::from_colors(
	[0x2e3440, 0x2e3440, 0x3b4252, 0x3e4555],
	[0xeceff4, 0xd8dee9, 0x4c566a],
	[0x88c0d0, 0x9eb5ce, 0xa3be8c, 0xebcb8b, 0xbf616a],
);
// https://github.com/morhetz/gruvbox/blob/master/colors/gruvbox.vim
const GRUVBOX_DARK: Palette = Palette::from_colors(
	[0x282828, 0x1d2021, 0x3c3836, 0x3c3836],
	[0xebdbb2, 0xbdae93, 0x665c54],
	[0xfe8019, 0x8aaa9e, 0xb8bb26, 0xfabd2f, 0xfb4934],
);
// https://github.com/atom/one-dark-syntax/blob/master/styles/colors.less
const ONE_DARK: Palette = Palette {
	status_error: 0xc199a3,
	..Palette::from_colors(
		[0x282c34, 0x21252b, 0x323842, 0x343a44],
		[0xabb2bf, 0x9da5b4, 0x4b5263],
		[0xc678dd, 0x61afef, 0x98c379, 0xe5c07b, 0xe06c75],
	)
}
.stronger_message_fill();
// https://github.com/ayu-theme/ayu-colors/blob/master/themes/dark.yaml
// Secondary text is brighter than the original comments to preserve UI readability.
const AYU_DARK: Palette = Palette::from_colors(
	[0x10141c, 0x0d1017, 0x141821, 0x25282f],
	[0xbfbdb6, 0x8a9199, 0x3e4b59],
	[0xe6b450, 0x59c2ff, 0xaad94c, 0xffb454, 0xf07178],
);
// https://github.com/rose-pine/neovim/blob/main/lua/rose-pine/palette.lua
const ROSE_PINE: Palette = Palette::from_colors(
	[0x191724, 0x1f1d2e, 0x26233a, 0x312e45],
	[0xe0def4, 0x9996b1, 0x524f67],
	[0xc4a7e7, 0x9ccfd8, 0x95b1ac, 0xf6c177, 0xeb6f92],
);
// https://github.com/rebelot/kanagawa.nvim/blob/master/lua/kanagawa/colors.lua (Wave)
const KANAGAWA: Palette = Palette::from_colors(
	[0x1f1f28, 0x16161d, 0x2a2a37, 0x2e2e3a],
	[0xdcd7ba, 0xc8c093, 0x54546d],
	[0x957fb8, 0x7e9cd8, 0x98bb6c, 0xe6c384, 0xff5d62],
);
// https://github.com/sainnhe/everforest/blob/master/autoload/everforest.vim (Dark hard)
const EVERFOREST: Palette = Palette::from_colors(
	[0x272e33, 0x1e2326, 0x2e383c, 0x323c3f],
	[0xd3c6aa, 0x9da9a0, 0x4f5b58],
	[0xa7c080, 0x7fbbb3, 0xa7c080, 0xdbbc7f, 0xe67e80],
);
// https://ethanschoonover.com/solarized/#the-values
// Use the lighter neutral tones for UI text on raised surfaces.
const SOLARIZED_DARK: Palette = Palette {
	status_success: 0x9cab30,
	status_warning: 0xc29f30,
	..Palette::from_colors(
		[0x002b36, 0x002b36, 0x073642, 0x123e49],
		[0xeee8d5, 0x98a5a5, 0x586e75],
		[0x2aa198, 0x66aad8, 0x859900, 0xb58900, 0xdc322f],
	)
};
// https://github.com/primer/github-vscode-theme/blob/main/src/colors.js
// Uses @primer/primitives 7.10.0, with the theme's foreground override.
const GITHUB_DARK: Palette = Palette::from_colors(
	[0x0d1117, 0x010409, 0x161b22, 0x20252c],
	[0xe6edf3, 0x8b949e, 0x30363d],
	[0xa371f7, 0x58a6ff, 0x3fb950, 0xd29922, 0xf85149],
);
// Light variants use the published canvas and color ramps. UI ink is adjusted where an
// editor's syntax or comment color would be too faint on the corresponding raised surface.
// https://github.com/folke/tokyonight.nvim/blob/main/extras/lua/tokyonight_day.lua
const TOKYO_DAY: Palette = Palette::light(
	[0xe1e2e7, 0xd0d5e3, 0xd0d5e3],
	[shade(0x3760bf, 30), shade(0x6172b0, 25), 0xb4b5b9],
	[
		shade(0x7847bd, 10),
		shade(0x2e7de9, 30),
		shade(0x587539, 20),
		shade(0x8c6c3e, 20),
		shade(0xc64343, 20),
	],
)
.stronger_message_fill();
// https://github.com/EdenEast/nightfox.nvim/blob/main/lua/nightfox/palette/dayfox.lua
const DAYFOX: Palette = Palette::light(
	[0xf6f2ee, 0xe4dcd4, 0xdbd1dd],
	[0x3d2b5a, 0x643f61, 0xaab0ad],
	[0x2848a9, 0x2848a9, shade(0x396847, 5), shade(0xac5402, 20), 0xa5222f],
);
// https://catppuccin.com/palette/#flavor-latte
const CATPPUCCIN_LATTE: Palette = Palette::light(
	[0xeff1f5, 0xdce0e8, 0xe6e9ef],
	[0x4c4f69, 0x5c5f77, 0xbcc0cc],
	[
		shade(0x8839ef, 10),
		shade(0x1e66f5, 15),
		shade(0x40a02b, 35),
		shade(0xdf8e1d, 40),
		shade(0xd20f39, 10),
	],
)
.stronger_message_fill();
// https://draculatheme.com/spec#color-palette (Alucard Classic)
const ALUCARD: Palette = Palette::light(
	[0xfffbeb, 0xece9df, 0xefeddc],
	[0x1f1f1f, 0x6c664b, 0xcfcfde],
	[0x644ac9, 0x036a96, 0x14710a, shade(0x846e15, 10), shade(0xcb3a2a, 10)],
);
// Nord specifies Snow Storm surfaces and Polar Night text for bright designs.
// https://www.nordtheme.com/docs/colors-and-palettes/
// https://github.com/nord-light/.github/blob/main/profile/README.md (independent editor ports)
const NORD_LIGHT: Palette = Palette::light(
	[0xeceff4, 0xe5e9f0, 0xd8dee9],
	[0x2e3440, 0x4c566a, 0xc8d0da],
	[shade(0x0c7482, 10), 0x3b5e85, shade(0x577140, 10), shade(0x7f6614, 10), shade(0xae4750, 10)],
);
// https://github.com/morhetz/gruvbox/blob/master/colors/gruvbox.vim (light, medium)
const GRUVBOX_LIGHT: Palette = Palette::light(
	[0xfbf1c7, 0xebdbb2, 0xf2e5bc],
	[0x3c3836, 0x665c54, 0xbdae93],
	[shade(0xaf3a03, 5), 0x076678, shade(0x79740e, 20), shade(0xb57614, 30), 0x9d0006],
);
// https://github.com/atom/one-light-syntax/blob/master/styles/colors.less
const ONE_LIGHT: Palette = Palette::light(
	[0xfafafa, 0xe5e5e6, 0xf0f0f1],
	[0x383a42, shade(0x696c77, 10), 0xa0a1a7],
	[0xa626a4, shade(0x4078f2, 20), shade(0x50a14f, 30), shade(0x986801, 15), shade(0xe45649, 25)],
);
// https://github.com/ayu-theme/ayu-colors/blob/master/themes/light.yaml
const AYU_LIGHT: Palette = Palette::light(
	[0xfcfcfc, 0xebeef0, 0xf8f9fa],
	[shade(mix(0xfcfcfc, 0x020a12, 64), 5), 0x626a73, 0xadaeb1],
	[
		shade(0xf29718, 40),
		shade(0x22a4e6, 35),
		shade(0x86b300, 40),
		shade(0xeba400, 45),
		shade(0xe65050, 20),
	],
)
.stronger_message_fill();
// https://github.com/rose-pine/neovim/blob/main/lua/rose-pine/palette.lua (Dawn)
const ROSE_PINE_DAWN: Palette = Palette::light(
	[0xfaf4ed, 0xfffaf3, 0xf2e9e1],
	[0x464261, shade(0x797593, 15), 0xcecacd],
	[shade(0x907aa9, 25), 0x286983, shade(0x6d8f89, 25), shade(0xea9d34, 40), shade(0xb4637a, 20)],
);
// https://github.com/rebelot/kanagawa.nvim/blob/master/lua/kanagawa/colors.lua (Lotus)
const KANAGAWA_LOTUS: Palette = Palette::light(
	[0xf2ecbc, 0xe5ddb0, 0xe7dba0],
	[shade(0x545464, 10), shade(0x716e61, 15), 0xd5cea3],
	[0x624c83, shade(0x4d699b, 10), shade(0x6f894e, 30), shade(0x836f4a, 20), shade(0xc84053, 20)],
)
.stronger_message_fill();
// https://github.com/sainnhe/everforest/blob/master/autoload/everforest.vim (Light hard)
const EVERFOREST_LIGHT: Palette = Palette::light(
	[0xfffbef, 0xf2efdf, 0xf8f5e4],
	[shade(0x5c6a72, 15), shade(0x829181, 25), 0xa6b0a0],
	[
		shade(0x8da101, 30),
		shade(0x3a94c5, 25),
		shade(0x8da101, 30),
		shade(0xdfa000, 40),
		shade(0xf85552, 25),
	],
)
.stronger_message_fill();
// https://ethanschoonover.com/solarized/#the-values (base3 and base2)
const SOLARIZED_LIGHT: Palette = Palette::light(
	[0xfdf6e3, 0xeee8d5, 0xeee8d5],
	[shade(0x586e75, 20), shade(0x657b83, 15), 0x93a1a1],
	[
		shade(0x2aa198, 30),
		shade(0x268bd2, 25),
		shade(0x859900, 30),
		shade(0xb58900, 30),
		shade(0xdc322f, 15),
	],
)
.stronger_message_fill();
// https://github.com/primer/github-vscode-theme/blob/main/src/colors.js (Primer Light)
const GITHUB_LIGHT: Palette = Palette::light(
	[0xffffff, 0xf6f8fa, 0xf6f8fa],
	[0x24292f, 0x57606a, 0xd0d7de],
	[0x8250df, 0x0969da, 0x1a7f37, shade(0x9a6700, 5), 0xcf222e],
);

#[derive(Debug, Eq, PartialEq)]
pub(crate) struct Palette {
	pub(crate) canvas: u32,
	pub(crate) shell_material: u32,
	pub(crate) content_material: u32,
	pub(crate) agent_sidebar_material: u32,
	pub(crate) agent_chat_overlay: u32,
	pub(crate) sidebar_material: u32,
	pub(crate) surface_raised_material: u32,
	pub(crate) composer_material: u32,
	pub(crate) message_material: u32,
	pub(crate) surface_overlay_material: u32,
	pub(crate) surface_hover: u32,
	pub(crate) selection_fill: u32,
	pub(crate) selection_hover: u32,
	pub(crate) selection_border: u32,
	pub(crate) control_selected_fill: u32,
	pub(crate) control_selected_hover: u32,
	pub(crate) control_selected_border: u32,
	pub(crate) line_strong: u32,
	pub(crate) text: u32,
	pub(crate) text_body: u32,
	pub(crate) text_muted: u32,
	pub(crate) accent: u32,
	pub(crate) primary_fill: u32,
	pub(crate) control_active_fill: u32,
	pub(crate) on_primary: u32,
	pub(crate) blue: u32,
	pub(crate) green: u32,
	pub(crate) amber: u32,
	pub(crate) error: u32,
	pub(crate) status_info: u32,
	pub(crate) status_success: u32,
	pub(crate) status_warning: u32,
	pub(crate) status_error: u32,
	/// Stable project-color slots; each theme supplies its own related hues.
	pub(crate) navigation_bases: [u32; 8],
	// Catalog order: mint, lilac, sky, peach, butter, cream, rose,
	// periwinkle, ice, sage, coral, midnight. Identity does not depend on theme.
	pub(crate) mascot_bases: [u32; 12],
}
impl Palette {
	// These presets have softer foregrounds. Keep the extra contrast in
	// their color tokens so scrolling and tint changes need no extra work.
	const fn stronger_message_fill(mut self) -> Self {
		self.message_material = (self.message_material & !0xff) | 0xcc;

		self
	}

	pub(crate) fn switch_track(&self, on: bool) -> u32 {
		if on { self.accent } else { mix(self.canvas, self.text, 23) }
	}

	pub(crate) fn navigation_icon(&self, slot: usize) -> u32 {
		mix(self.navigation_bases[slot], self.text, 18)
	}

	pub(crate) fn hover_fill(&self) -> u32 {
		(self.text << 8) | 0x0c
	}

	pub(crate) fn pressed_fill(&self) -> u32 {
		(self.text << 8) | 0x18
	}

	pub(crate) fn primary_hover(&self) -> u32 {
		// Move away from the label color even when the theme uses white lettering.
		mix(self.primary_fill, if self.on_primary == 0xffffff { 0 } else { 0xffffff }, 8)
	}

	// A light editor accent may be suitable on white but unreadable on panels.
	// Each entry supplies the light family's own surfaces and inks. Adjust the
	// semantic colors toward dark ink for readable controls, links and statuses.
	const fn light(backgrounds: [u32; 3], foregrounds: [u32; 3], accents: [u32; 5]) -> Self {
		let [canvas, sidebar, raised] = backgrounds;
		let message = mix(raised, foregrounds[0], 15);
		let mut palette =
			Self::from_colors([canvas, sidebar, raised, message], foregrounds, accents);

		palette.text_body = mix(palette.text, palette.text_muted, 25);
		palette.text_muted = shade(palette.text_muted, 14);
		palette.blue = shade(palette.blue, 15);
		palette.green = shade(palette.green, 15);
		palette.amber = shade(palette.amber, 15);
		palette.error = shade(palette.error, 15);
		palette.on_primary = 0xffffff;
		palette.control_active_fill = mix(palette.accent, palette.text, 18);
		palette.status_info = palette.blue;
		palette.status_success = palette.green;
		palette.status_warning = palette.amber;
		palette.status_error = palette.error;

		palette
	}

	// Backgrounds: canvas, sidebar, raised, message. Foregrounds: text, muted, border.
	// Accents: primary, link, success, warning, error. Keep native glass translucent.
	const fn from_colors(backgrounds: [u32; 4], foregrounds: [u32; 3], accents: [u32; 5]) -> Self {
		let [canvas, sidebar, raised, message] = backgrounds;
		let [text, muted, border] = foregrounds;
		let [accent, blue, green, amber, error] = accents;

		Self {
			canvas,
			shell_material: (canvas << 8) | 0xb0,
			content_material: (canvas << 8) | 0x78,
			agent_sidebar_material: (sidebar << 8) | 0x90,
			agent_chat_overlay: (canvas << 8) | 0x0e,
			sidebar_material: (sidebar << 8) | 0x84,
			surface_raised_material: (raised << 8) | 0x46,
			composer_material: (raised << 8) | 0x88,
			message_material: message_material(message),
			surface_overlay_material: (raised << 8) | 0xd8,
			surface_hover: raised,
			selection_fill: (accent << 8) | 0x1c,
			selection_hover: (accent << 8) | 0x24,
			selection_border: (accent << 8) | 0x88,
			control_selected_fill: (text << 8) | 0x18,
			control_selected_hover: (accent << 8) | 0x24,
			control_selected_border: (text << 8) | 0x0c,
			line_strong: border,
			text,
			text_body: text,
			text_muted: muted,
			accent,
			primary_fill: accent,
			control_active_fill: accent,
			on_primary: canvas,
			blue,
			green,
			amber,
			error,
			// Small status labels need more light than large chart marks.
			status_info: mix(blue, text, 25),
			status_success: mix(green, text, 12),
			status_warning: mix(amber, text, 15),
			status_error: mix(error, text, 60),
			navigation_bases: [
				mix(blue, text, 20),
				mix(green, blue, 35),
				mix(green, amber, 30),
				mix(amber, text, 20),
				mix(amber, error, 55),
				mix(error, accent, 50),
				mix(accent, blue, 20),
				mix(text, blue, 45),
			],
			mascot_bases: [
				mix(blue, green, 35),
				mix(accent, blue, 25),
				blue,
				mix(error, amber, 25),
				amber,
				mix(text, amber, 12),
				error,
				mix(blue, accent, 45),
				mix(blue, text, 25),
				green,
				mix(error, amber, 12),
				mix(blue, canvas, 18),
			],
		}
	}
}

/// The account controls and menu use the same chart ink in every workspace theme.
pub(crate) fn usage_chart_ink(dark: bool) -> u32 {
	if dark { DECODEX_DARK.blue } else { DECODEX_LIGHT.status_info }
}

/// Mix authored palette channels once, before character geometry is cached.
pub(crate) const fn mix(a: u32, b: u32, percent: u32) -> u32 {
	const fn channel(a: u32, b: u32, percent: u32, shift: u32) -> u32 {
		(((a >> shift) & 255) * (100 - percent) + ((b >> shift) & 255) * percent) / 100
	}

	(channel(a, b, percent, 16) << 16)
		| (channel(a, b, percent, 8) << 8)
		| channel(a, b, percent, 0)
}

// Decodex uses one low-chroma blue scale from the frame to the reading surfaces.
// Brighter blues mark actions; nearby blue-gray steps distinguish content and controls.
// Solid controls have a separate foreground; text accents do not set button brightness.
// Sent messages sit on the window material. Let that surface supply its
// glass style and tint once, without a second backdrop for each list row.
const fn message_material(color: u32) -> u32 {
	(color << 8) | 0x80
}

// Preserve the source hue when an editor color needs more contrast for a UI role.
const fn shade(source: u32, percent: u32) -> u32 {
	mix(source, 0x000000, percent)
}

#[cfg(test)]
mod tests {
	use crate::settings::colors::{self, PRESETS};

	fn luminance(color: u32) -> f32 {
		let linear = |shift: u32| {
			let value = ((color >> shift) & 255) as f32 / 255.;

			if value <= 0.04045 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
		};

		0.2126 * linear(16) + 0.7152 * linear(8) + 0.0722 * linear(0)
	}

	fn contrast(ink: u32, fill: u32) -> f32 {
		let (a, b) = (luminance(ink), luminance(fill));

		(a.max(b) + 0.05) / (a.min(b) + 0.05)
	}

	#[test]
	fn toolbar_text_and_flat_actions_remain_visible_on_each_composer() {
		for (theme, _, dark, light) in PRESETS {
			for p in [dark, light] {
				let surface = p.composer_material;
				let fill = colors::mix(p.canvas, surface >> 8, (surface & 255) * 100 / 255);

				assert!(
					contrast(p.accent, fill) >= 3.,
					"{theme} action {:x} on {fill:x}",
					p.accent
				);
				assert!(
					contrast(p.text_body, fill) >= 4.5,
					"{theme} reading {:x} on {fill:x}",
					p.text_body
				);
			}
		}
	}

	#[test]
	fn switch_states_are_distinct_in_every_theme() {
		for (name, _, dark, light) in PRESETS {
			for c in [dark, light] {
				let on = c.switch_track(true);
				let off = c.switch_track(false);

				assert!(contrast(on, off) >= 2., "{name} track {on:x} {off:x}");
				assert!(contrast(on, c.canvas) >= 3., "{name} on");
			}
		}
	}

	#[test]
	fn navigation_and_selected_labels_keep_their_contrast_in_every_theme() {
		for (theme, _, dark, light) in PRESETS {
			for colors in [dark, light] {
				let sidebar = colors.sidebar_material >> 8;

				assert!(contrast(colors.text, sidebar) >= 4.5, "{theme} sidebar");

				for slot in 0..colors.navigation_bases.len() {
					assert!(
						contrast(colors.navigation_icon(slot), sidebar) >= 3.,
						"{theme} icon {slot}"
					);
				}
				for surface in [
					colors.canvas,
					colors.surface_overlay_material >> 8,
					colors.surface_raised_material >> 8,
				] {
					for fill in [
						colors.selection_fill,
						colors.selection_hover,
						colors.control_selected_fill,
						colors.control_selected_hover,
					] {
						let blended = colors::mix(surface, fill >> 8, (fill & 255) * 100 / 255);

						assert!(
							contrast(colors.text, blended) >= 4.5,
							"{theme} selection {fill:x}"
						);
					}
				}

				assert!(contrast(colors.on_primary, colors.primary_fill) >= 4.5, "{theme} primary");
				assert!(
					contrast(colors.on_primary, colors.primary_hover()) >= 4.5,
					"{theme} primary hover"
				);
			}
		}
	}
}
