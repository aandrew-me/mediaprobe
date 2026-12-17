#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod preview;
mod probe;

use gpui::{
    div, img, prelude::*, px, rgb, rgba, size, AnyElement, App, AppContext, AsyncApp,
    Bounds, ClipboardItem, Context, Entity, ExternalPaths, FontWeight, Image, ImageFormat,
    ObjectFit, Window, WindowBounds, WindowOptions,
};
use preview::{build_preview, Preview};
use probe::{
    format_bitrate_human, format_bytes_short, format_duration_friendly, probe_file, MediaProbe,
    StreamKind,
};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

const APP_NAME: &str = "MediaProbe";
const ICON_PNG: &[u8] = include_bytes!("../assets/icon.png");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveTab {
    Overview,
    Streams,
    Metadata,
    Json,
}

struct AppState {
    current_probe: Option<MediaProbe>,
    preview: Option<Preview>,
    error_message: Option<String>,
    active_tab: ActiveTab,
    copied_status: Option<&'static str>,
    app_icon: Arc<Image>,
    dark_mode: bool,
}

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
fn register_unix_fonts(cx: &App) {
    // GPUI maps ".SystemUIFont" to "IBM Plex Sans" on Linux/FreeBSD; embed all 4 UI weights so
    // systems without desktop fonts still render crisply.
    let _ = cx.text_system().add_fonts(vec![
        std::borrow::Cow::Borrowed(include_bytes!("../assets/fonts/IBMPlexSans-Regular.ttf")),
        std::borrow::Cow::Borrowed(include_bytes!("../assets/fonts/IBMPlexSans-Medium.ttf")),
        std::borrow::Cow::Borrowed(include_bytes!("../assets/fonts/IBMPlexSans-SemiBold.ttf")),
        std::borrow::Cow::Borrowed(include_bytes!("../assets/fonts/IBMPlexSans-Bold.ttf")),
    ]);
}

#[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
fn register_unix_fonts(_cx: &App) {}

impl AppState {
    fn theme(&self) -> &'static Theme {
        if self.dark_mode { &DARK } else { &LIGHT }
    }

    fn new(initial_path: Option<PathBuf>) -> Self {
        let mut state = Self {
            current_probe: None,
            preview: None,
            error_message: None,
            active_tab: ActiveTab::Overview,
            copied_status: None,
            app_icon: Arc::new(Image::from_bytes(ImageFormat::Png, ICON_PNG.to_vec())),
            dark_mode: load_dark_mode(),
        };
        if let Some(p) = initial_path {
            state.load_file(&p);
        }
        state
    }

    fn pick_and_load_file(&mut self, cx: &mut Context<Self>) {
        if let Some(path) = rfd::FileDialog::new().pick_file() {
            self.load_file(&path);
            cx.notify();
        }
    }

    fn load_file(&mut self, path: &Path) {
        self.copied_status = None;
        match probe_file(path) {
            Ok(probe) => {
                self.preview = build_preview(path, &probe);
                self.current_probe = Some(probe);
                self.error_message = None;
            }
            Err(err) => {
                self.error_message = Some(err);
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Theme {
    bg_page: u32,
    bg_card: u32,
    bg_subtle: u32,
    bg_hover: u32,
    bg_code: u32,
    border_subtle: u32,
    border_strong: u32,
    text_white: u32,
    text_primary: u32,
    text_muted: u32,
    text_dim: u32,
    btn_primary_bg: u32,
    btn_primary_hover: u32,
    btn_primary_text: u32,
    color_success: u32,
    color_error: u32,
    error_bg: u32,
    error_border: u32,
    accent: u32,
    video: u32,
    audio: u32,
    subtitle: u32,
    image: u32,
}

const DARK: Theme = Theme {
    bg_page: 0x09090b,
    bg_card: 0x111114,
    bg_subtle: 0x18181b,
    bg_hover: 0x27272a,
    bg_code: 0x0c0c0e,
    border_subtle: 0x27272a,
    border_strong: 0x3f3f46,
    text_white: 0xffffff,
    text_primary: 0xf4f4f5,
    text_muted: 0xa1a1aa,
    text_dim: 0x71717a,
    btn_primary_bg: 0xfafafa,
    btn_primary_hover: 0xe4e4e7,
    btn_primary_text: 0x09090b,
    color_success: 0x4ade80,
    color_error: 0xf87171,
    error_bg: 0x1f1215,
    error_border: 0x4c1d24,
    accent: 0x60a5fa,
    video: 0x60a5fa,
    audio: 0x4ade80,
    subtitle: 0xfbbf24,
    image: 0xc084fc,
};

const LIGHT: Theme = Theme {
    bg_page: 0xfafafa,
    bg_card: 0xffffff,
    bg_subtle: 0xf4f4f5,
    bg_hover: 0xe4e4e7,
    bg_code: 0xf4f4f5,
    border_subtle: 0xe4e4e7,
    border_strong: 0xd4d4d8,
    text_white: 0x09090b,
    text_primary: 0x18181b,
    text_muted: 0x52525b,
    text_dim: 0x71717a,
    btn_primary_bg: 0x18181b,
    btn_primary_hover: 0x27272a,
    btn_primary_text: 0xfafafa,
    color_success: 0x16a34a,
    color_error: 0xdc2626,
    error_bg: 0xfef2f2,
    error_border: 0xfecaca,
    accent: 0x2563eb,
    video: 0x2563eb,
    audio: 0x16a34a,
    subtitle: 0xd97706,
    image: 0x9333ea,
};

impl Render for AppState {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme();
        let has_probe = self.current_probe.is_some();

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(t.bg_page))
            .text_color(rgb(t.text_primary))
            .id("root-container")
            .on_drop(cx.listener(|this, external_paths: &ExternalPaths, _, cx| {
                if let Some(path) = external_paths.paths().first() {
                    this.load_file(path);
                    cx.notify();
                }
            }))
            .child(self.render_header(cx))
            .child(
                div()
                    .flex_1()
                    .w_full()
                    .id("main-scroll-pane")
                    .overflow_y_scroll()
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .items_center()
                            .px_6()
                            .py_6()
                            .child(
                                div()
                                    .w_full()
                                    .max_w(px(960.0))
                                    .flex()
                                    .flex_col()
                                    .gap_5()
                                    .when_some(self.error_message.as_ref(), |this, err| {
                                        this.child(
                                            div()
                                                .p_4()
                                                .bg(rgb(t.error_bg))
                                                .border_1()
                                                .border_color(rgb(t.error_border))
                                                .rounded_lg()
                                                .text_sm()
                                                .text_color(rgb(t.color_error))
                                                .child(format!("Could not read file: {}", err)),
                                        )
                                    })
                                    .child(if has_probe {
                                        self.render_probe_view(cx)
                                    } else {
                                        self.render_empty_state(cx)
                                    }),
                            ),
                    ),
            )
    }
}

impl AppState {
    fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme();
        let has_probe = self.current_probe.is_some();
        let status_msg = self.copied_status;

        div()
            .w_full()
            .h(px(60.0))
            .px_6()
            .flex()
            .flex_row()
            .items_center()
            .justify_center()
            .bg(rgb(t.bg_page))
            .border_b_1()
            .border_color(rgb(t.border_subtle))
            .child(
                div()
                    .w_full()
                    .max_w(px(960.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_3()
                            .min_w(px(0.0))
                            .child(
                                img(self.app_icon.clone())
                                    .flex_shrink_0()
                                    .w(px(28.0))
                                    .h(px(28.0)),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_base()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(t.text_white))
                                    .child(APP_NAME),
                            )
                            .child(
                                div()
                                    .min_w(px(0.0))
                                    .truncate()
                                    .px_2()
                                    .py(px(2.0))
                                    .bg(rgb(t.bg_subtle))
                                    .border_1()
                                    .border_color(rgb(t.border_subtle))
                                    .rounded_full()
                                    .text_xs()
                                    .text_color(rgb(t.text_muted))
                                    .child("Media Inspector"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .flex_shrink_0()
                            .gap_2()
                            .when_some(status_msg, |this, msg| {
                                this.child(
                                    div()
                                        .mr_2()
                                        .text_xs()
                                        .text_color(rgb(t.color_success))
                                        .child(msg),
                                )
                            })
                            .child(
                                div()
                                    .px_3()
                                    .py(px(6.0))
                                    .bg(rgb(t.bg_subtle))
                                    .border_1()
                                    .border_color(rgb(t.border_subtle))
                                    .rounded_md()
                                    .cursor_pointer()
                                    .hover(|s| s.border_color(rgb(t.border_strong)))
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(t.text_white))
                                    .id("theme-toggle-btn")
                                    .child(theme_icon(t, self.dark_mode))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.dark_mode = !this.dark_mode;
                                        save_dark_mode(this.dark_mode);
                                        cx.notify();
                                    })),
                            )
                            .when(has_probe, |this| {
                                this.child(
                                    div()
                                        .px_3()
                                        .py(px(6.0))
                                        .bg(rgb(t.bg_subtle))
                                        .border_1()
                                        .border_color(rgb(t.border_subtle))
                                        .rounded_md()
                                        .cursor_pointer()
                                        .hover(|s| {
                                            s.bg(rgb(t.bg_hover))
                                                .border_color(rgb(t.border_strong))
                                        })
                                        .text_sm()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(rgb(t.text_white))
                                        .id("copy-json-btn")
                                        .child("Copy JSON")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if let Some(ref probe) = this.current_probe {
                                                if let Ok(json) =
                                                    serde_json::to_string_pretty(probe)
                                                {
                                                    cx.write_to_clipboard(
                                                        ClipboardItem::new_string(json),
                                                    );
                                                    this.copied_status = Some("Copied JSON");
                                                    cx.notify();
                                                }
                                            }
                                        })),
                                )
                            })
                            .child(
                                div()
                                    .px_3()
                                    .py(px(6.0))
                                    .bg(rgb(t.btn_primary_bg))
                                    .rounded_md()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(t.btn_primary_hover)))
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(t.btn_primary_text))
                                    .id("open-file-btn")
                                    .child("Open File")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.pick_and_load_file(cx);
                                    })),
                            ),
                    ),
            )
    }

    fn render_empty_state(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme();
        div()
            .w_full()
            .py_16()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w_full()
                    .max_w(px(560.0))
                    .p_10()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .border_1()
                    .border_dashed()
                    .border_color(rgb(t.border_strong))
                    .rounded_xl()
                    .bg(rgb(t.bg_card))
                    .hover(|s| s.bg(rgb(t.bg_subtle)).border_color(rgb(t.text_muted)))
                    .cursor_pointer()
                    .id("drop-box")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.pick_and_load_file(cx);
                    }))
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::SEMIBOLD)
                            .mb_1()
                            .text_color(rgb(t.text_white))
                            .child("Inspect any media file"),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(t.text_muted))
                            .mb_6()
                            .child("Drop a video, audio, or image file here — or click to browse"),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .justify_center()
                            .gap_2()
                            .child(pill("MP4", t))
                            .child(pill("MKV", t))
                            .child(pill("MOV", t))
                            .child(pill("WebM", t))
                            .child(pill("MP3", t))
                            .child(pill("FLAC", t))
                            .child(pill("WAV", t))
                            .child(pill("OGG", t))
                            .child(pill("Images", t)),
                    ),
            )
            .into_any_element()
    }

    fn render_probe_view(&self, cx: &mut Context<Self>) -> AnyElement {
        let probe = match &self.current_probe {
            Some(p) => p,
            None => return div().child("No media loaded").into_any_element(),
        };

        div()
            .flex()
            .flex_col()
            .gap_5()
            .child(self.render_summary_card(probe))
            .child(self.render_tabs_bar(probe, cx))
            .child(match self.active_tab {
                ActiveTab::Overview => self.render_overview_tab(probe),
                ActiveTab::Streams => self.render_streams_tab(probe),
                ActiveTab::Metadata => self.render_metadata_tab(probe),
                ActiveTab::Json => self.render_json_tab(probe),
            })
            .into_any_element()
    }

    fn render_summary_card(&self, probe: &MediaProbe) -> impl IntoElement {
        let t = self.theme();
        let video_count = probe
            .streams
            .iter()
            .filter(|s| s.stream_type == StreamKind::Video)
            .count();
        let audio_count = probe
            .streams
            .iter()
            .filter(|s| s.stream_type == StreamKind::Audio)
            .count();
        let sub_count = probe
            .streams
            .iter()
            .filter(|s| s.stream_type == StreamKind::Subtitle)
            .count();
        let img_count = probe
            .streams
            .iter()
            .filter(|s| s.stream_type == StreamKind::Image)
            .count();

        // Duration and bitrate do not exist for still images (or some containers): omit them.
        let duration_label = probe.duration_seconds.map(format_duration_friendly);
        let bitrate_label = probe.overall_bitrate_kbps.map(format_bitrate_human);

        div()
            .p_6()
            .bg(rgb(t.bg_card))
            .border_1()
            .border_color(rgb(t.border_subtle))
            .rounded_xl()
            .flex()
            .flex_col()
            .gap_5()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .justify_between()
                    .gap_4()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .flex()
                            .flex_row()
                            .items_start()
                            .gap_4()
                            .when_some(self.preview.as_ref(), |this, preview| match preview {
                                Preview::ImageFile(path) => this.child(preview_thumb(
                                    img(path.clone()).w_full().h_full().object_fit(ObjectFit::Contain), t
                                )),
                                Preview::Image(image) => this.child(preview_thumb(
                                    img(image.clone()).w_full().h_full().object_fit(ObjectFit::Contain), t
                                )),
                                Preview::Unavailable => this,
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .w_full()
                                            .truncate()
                                            .text_xl()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(rgb(t.text_white))
                                            .child(probe.file_name.clone()),
                                    )
                                    .child(
                                        div()
                                            .w_full()
                                            .text_sm()
                                            .text_color(rgb(t.text_primary))
                                            .child(probe.human_summary()),
                                    )
                                    .child(
                                        div()
                                            .w_full()
                                            .truncate()
                                            .text_xs()
                                            .text_color(rgb(t.text_dim))
                                            .child(probe.file_path.clone()),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_shrink_0()
                            .gap_2()
                            .when(video_count > 0, |this| {
                                this.child(colored_pill(
                                    &pluralize(video_count, "Video"),
                                    kind_color(t, StreamKind::Video),
                                ))
                            })
                            .when(audio_count > 0, |this| {
                                this.child(colored_pill(
                                    &pluralize(audio_count, "Audio"),
                                    kind_color(t, StreamKind::Audio),
                                ))
                            })
                            .when(sub_count > 0, |this| {
                                this.child(colored_pill(
                                    &pluralize(sub_count, "Subtitle"),
                                    kind_color(t, StreamKind::Subtitle),
                                ))
                            })
                            .when(img_count > 0, |this| {
                                this.child(colored_pill(
                                    &pluralize(img_count, "Image"),
                                    kind_color(t, StreamKind::Image),
                                ))
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap_3()
                    .child(stat_tile("FORMAT", &probe.short_format(), t))
                    .child(stat_tile("FILE SIZE", &format_bytes_short(probe.file_size), t))
                    .when_some(duration_label, |this, label| {
                        this.child(stat_tile("DURATION", &label, t))
                    })
                    .when_some(bitrate_label, |this, label| {
                        this.child(stat_tile("BITRATE", &label, t))
                    })
                    .child(stat_tile("TRACKS", &probe.streams.len().to_string(), t)),
            )
    }

    fn render_tabs_bar(&self, probe: &MediaProbe, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme();
        let current = self.active_tab;
        let streams_label = format!("Streams ({})", probe.streams.len());
        let meta_label = format!("Metadata ({})", probe.container_tags.len());

        div()
            .flex()
            .flex_row()
            .child(
                div()
                    .p_1()
                    .bg(rgb(t.bg_subtle))
                    .border_1()
                    .border_color(rgb(t.border_subtle))
                    .rounded_lg()
                    .flex()
                    .flex_row()
                    .gap_1()
                    .child(tab_button(
                        "tab-overview",
                        "Overview",
                        current == ActiveTab::Overview,
                        t,
                        cx.listener(|this, _, _, cx| {
                            this.active_tab = ActiveTab::Overview;
                            cx.notify();
                        }),
                    ))
                    .child(tab_button(
                        "tab-streams",
                        &streams_label,
                        current == ActiveTab::Streams,
                        t,
                        cx.listener(|this, _, _, cx| {
                            this.active_tab = ActiveTab::Streams;
                            cx.notify();
                        }),
                    ))
                    .child(tab_button(
                        "tab-metadata",
                        &meta_label,
                        current == ActiveTab::Metadata,
                        t,
                        cx.listener(|this, _, _, cx| {
                            this.active_tab = ActiveTab::Metadata;
                            cx.notify();
                        }),
                    ))
                    .child(tab_button(
                        "tab-json",
                        "Raw JSON",
                        current == ActiveTab::Json,
                        t,
                        cx.listener(|this, _, _, cx| {
                            this.active_tab = ActiveTab::Json;
                            cx.notify();
                        }),
                    )),
            )
    }

    fn render_overview_tab(&self, probe: &MediaProbe) -> AnyElement {
        let t = self.theme();
        let mut details: Vec<(&str, String)> = vec![
            ("Format", probe.format_long_name.clone()),
            ("Technical ID", probe.format_name.clone()),
            ("File Size", probe.file_size_human.clone()),
        ];
        if let Some(secs) = probe.duration_seconds {
            let duration_text = match &probe.duration_human {
                Some(ts) => format!("{} ({})", format_duration_friendly(secs), ts),
                None => format_duration_friendly(secs),
            };
            details.push(("Duration", duration_text));
        }
        if let Some(kbps) = probe.overall_bitrate_kbps {
            details.push(("Overall Bitrate", format_bitrate_human(kbps)));
        }
        let detail_count = details.len();

        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                section_card("File & Container Details", t).child(
                    div()
                        .flex()
                        .flex_col()
                        .children(details.into_iter().enumerate().map(|(i, (k, v))| {
                            key_val_row(k, &v, i + 1 < detail_count, t)
                        })),
                ),
            )
            .child(
                section_card("Tracks & Streams", t).child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .children(probe.streams.iter().map(|s| {
                            div()
                                .px_4()
                                .py_3()
                                .bg(rgb(t.bg_subtle))
                                .border_1()
                                .border_color(rgb(t.border_subtle))
                                .rounded_lg()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap_4()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap_3()
                                        .child(pill(&format!("#{}", s.index + 1), t))
                                        .child(colored_pill(
                                            s.stream_type.as_str(),
                                            kind_color(t, s.stream_type),
                                        ))
                                        .child(
                                            div()
                                                .min_w(px(0.0))
                                                .truncate()
                                                .text_sm()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(rgb(t.text_white))
                                                .child(s.codec_long_name.clone()),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .truncate()
                                        .text_right()
                                        .text_sm()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(rgb(t.text_white))
                                        .child(s.human_summary()),
                                )
                        })),
                ),
            )
            .into_any_element()
    }

    fn render_streams_tab(&self, probe: &MediaProbe) -> AnyElement {
        let t = self.theme();
        div()
            .flex()
            .flex_col()
            .gap_4()
            .children(probe.streams.iter().map(|stream| {
                let total = stream.properties.len();
                let summary = stream.human_summary();
                div()
                    .p_5()
                    .bg(rgb(t.bg_card))
                    .border_1()
                    .border_color(rgb(t.border_subtle))
                    .rounded_xl()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .child(colored_pill(
                                        &format!(
                                            "Track #{} • {}",
                                            stream.index + 1,
                                            stream.stream_type.as_str()
                                        ),
                                        kind_color(t, stream.stream_type),
                                    ))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(0.0))
                                            .truncate()
                                            .ml_1()
                                            .text_base()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(t.text_white))
                                            .child(format!(
                                                "{} ({})",
                                                stream.codec_long_name, stream.codec_name
                                            )),
                                    ),
                            )
                            .when(!summary.is_empty(), |this| {
                                this.child(
                                    div()
                                        .text_sm()
                                        .text_color(rgb(t.text_muted))
                                        .child(summary),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .px_4()
                            .py_1()
                            .bg(rgb(t.bg_subtle))
                            .border_1()
                            .border_color(rgb(t.border_subtle))
                            .rounded_lg()
                            .children(stream.properties.iter().enumerate().map(|(i, (k, v))| {
                                key_val_row(&humanize_key(k), v, i + 1 < total, t)
                            })),
                    )
            }))
            .into_any_element()
    }

    fn render_metadata_tab(&self, probe: &MediaProbe) -> AnyElement {
        let t = self.theme();
        let total = probe.container_tags.len();
        section_card("Tags & Metadata", t)
            .child(if probe.container_tags.is_empty() {
                div()
                    .py_4()
                    .text_sm()
                    .text_color(rgb(t.text_muted))
                    .child("This file does not contain embedded metadata tags.")
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .flex_col()
                    .children(probe.container_tags.iter().enumerate().map(|(i, (k, v))| {
                        key_val_row(&humanize_key(k), v, i + 1 < total, t)
                    }))
                    .into_any_element()
            })
            .into_any_element()
    }

    fn render_json_tab(&self, probe: &MediaProbe) -> AnyElement {
        let t = self.theme();
        let json_str = serde_json::to_string_pretty(probe).unwrap_or_else(|_| "{}".to_string());

        section_card("JSON Output", t)
            .child(
                div()
                    .p_4()
                    .bg(rgb(t.bg_code))
                    .border_1()
                    .border_color(rgb(t.border_subtle))
                    .rounded_lg()
                    .text_xs()
                    .text_color(rgb(t.text_primary))
                    .child(json_str),
            )
            .into_any_element()
    }
}

fn pluralize(count: usize, noun: &str) -> String {
    if count == 1 || noun == "Audio" {
        format!("{} {}", count, noun)
    } else {
        format!("{} {}s", count, noun)
    }
}

pub fn humanize_key(key: &str) -> String {
    match key {
        "track_id" => return "Track ID".to_string(),
        "track_number" => return "Track Number".to_string(),
        "sample_rate" => return "Sample Rate".to_string(),
        "frame_rate" => return "Frame Rate".to_string(),
        "aspect_ratio" => return "Aspect Ratio".to_string(),
        "sample_count" => return "Frames / Samples".to_string(),
        "timescale" => return "Timescale".to_string(),
        "bits_per_sample" | "bit_depth" => return "Bit Depth".to_string(),
        "bits_per_coded_sample" => return "Coded Bit Depth".to_string(),
        "time_base" => return "Time Base".to_string(),
        "display_resolution" => return "Display Size".to_string(),
        "default_flag" => return "Default Track".to_string(),
        "forced_flag" => return "Forced Track".to_string(),
        "major_brand" => return "Container Brand".to_string(),
        "minor_version" => return "Format Version".to_string(),
        "compatible_brands" => return "Compatible Brands".to_string(),
        "muxing_app" => return "Muxer".to_string(),
        "writing_app" => return "Encoder / App".to_string(),
        "date_utc" => return "Created (UTC)".to_string(),
        _ => {}
    }

    // Convert snake_case or PascalCase/camelCase into Title Case words
    let mut out = String::with_capacity(key.len() + 4);
    let mut new_word = true;
    for ch in key.chars() {
        if ch == '_' || ch == '-' {
            if !out.ends_with(' ') && !out.is_empty() {
                out.push(' ');
            }
            new_word = true;
        } else if ch.is_uppercase() && !new_word {
            out.push(' ');
            out.push(ch);
            new_word = false;
        } else if new_word {
            for upper in ch.to_uppercase() {
                out.push(upper);
            }
            new_word = false;
        } else {
            out.push(ch);
        }
    }
    out
}

/// Sun in dark mode (switch to light), crescent moon in light mode.
fn theme_icon(t: &Theme, dark: bool) -> AnyElement {
    let frame = div().relative().w(px(14.0)).h(px(14.0));
    if dark {
        let color = rgb(t.text_white);
        frame
            .child(
                div()
                    .absolute()
                    .top(px(4.0))
                    .left(px(4.0))
                    .w(px(6.0))
                    .h(px(6.0))
                    .rounded_full()
                    .bg(color),
            )
            .child(div().absolute().top(px(0.0)).left(px(6.0)).w(px(2.0)).h(px(3.0)).rounded_full().bg(color))
            .child(div().absolute().bottom(px(0.0)).left(px(6.0)).w(px(2.0)).h(px(3.0)).rounded_full().bg(color))
            .child(div().absolute().left(px(0.0)).top(px(6.0)).w(px(3.0)).h(px(2.0)).rounded_full().bg(color))
            .child(div().absolute().right(px(0.0)).top(px(6.0)).w(px(3.0)).h(px(2.0)).rounded_full().bg(color))
            .into_any_element()
    } else {
        frame
            .child(
                div()
                    .absolute()
                    .top(px(0.0))
                    .left(px(0.0))
                    .w(px(14.0))
                    .h(px(14.0))
                    .rounded_full()
                    .bg(rgb(t.text_white)),
            )
            .child(
                // Bite out of the disc; must match the button background (no bg change on hover).
                div()
                    .absolute()
                    .top(px(-2.0))
                    .left(px(4.0))
                    .w(px(13.0))
                    .h(px(13.0))
                    .rounded_full()
                    .bg(rgb(t.bg_subtle)),
            )
            .into_any_element()
    }
}

fn theme_file() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    let base = std::env::var_os("APPDATA").map(PathBuf::from);
    #[cfg(target_os = "macos")]
    let base = std::env::var_os("HOME")
        .map(|h| PathBuf::from(h).join("Library").join("Application Support"));
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")));
    base.map(|b| b.join("MediaProbe").join("theme"))
}

fn load_dark_mode() -> bool {
    theme_file()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .map(|s| s.trim() != "light")
        .unwrap_or(true)
}

fn save_dark_mode(dark: bool) {
    if let Some(path) = theme_file() {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, if dark { "dark" } else { "light" });
    }
}

fn preview_thumb(content: impl IntoElement, t: &Theme) -> impl IntoElement {
    div()
        .flex_shrink_0()
        .w(px(112.0))
        .h(px(72.0))
        .flex()
        .items_center()
        .justify_center()
        .bg(rgb(t.bg_subtle))
        .border_1()
        .border_color(rgb(t.border_subtle))
        .rounded_lg()
        .overflow_hidden()
        .child(content)
}

fn section_card(title: &str, t: &Theme) -> gpui::Div {
    div()
        .p_5()
        .bg(rgb(t.bg_card))
        .border_1()
        .border_color(rgb(t.border_subtle))
        .rounded_xl()
        .flex()
        .flex_col()
        .gap_3()
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .child(div().w(px(6.0)).h(px(6.0)).rounded_full().bg(rgb(t.accent)))
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(t.text_white))
                        .child(title.to_string()),
                ),
        )
}

fn stat_tile(label: &str, value: &str, t: &Theme) -> impl IntoElement {
    div()
        .flex_1()
        .min_w(px(0.0))
        .p_3()
        .bg(rgb(t.bg_subtle))
        .border_1()
        .border_color(rgb(t.border_subtle))
        .rounded_lg()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .w_full()
                .truncate()
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(t.text_dim))
                .child(label.to_string()),
        )
        .child(
            div()
                .w_full()
                .truncate()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(t.text_white))
                .child(value.to_string()),
        )
}

fn key_val_row(key: &str, value: &str, border_bottom: bool, t: &Theme) -> impl IntoElement {
    let row = div()
        .flex()
        .flex_row()
        .justify_between()
        .items_center()
        .gap_4()
        .py(px(10.0))
        .px_2()
        .hover(|s| s.bg(rgb(t.bg_hover)))
        .child(
            div()
                .flex_shrink_0()
                .max_w(px(240.0))
                .truncate()
                .text_sm()
                .text_color(rgb(t.text_muted))
                .child(key.to_string()),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .text_right()
                .text_sm()
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(t.text_white))
                .child(value.to_string()),
        );

    if border_bottom {
        row.border_b_1().border_color(rgb(t.border_subtle))
    } else {
        row
    }
}

fn pill(text: &str, t: &Theme) -> impl IntoElement {
    div()
        .flex_shrink_0()
        .px(px(10.0))
        .py(px(3.0))
        .rounded_full()
        .bg(rgb(t.bg_subtle))
        .border_1()
        .border_color(rgb(t.border_strong))
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(t.text_white))
        .child(text.to_string())
}

/// Packs a color and alpha into gpui's `rgba(0xRRGGBBAA)` format.
fn tint(color: u32, alpha: u8) -> u32 {
    (color << 8) | alpha as u32
}

fn kind_color(t: &Theme, kind: StreamKind) -> u32 {
    match kind {
        StreamKind::Video => t.video,
        StreamKind::Audio => t.audio,
        StreamKind::Subtitle => t.subtitle,
        StreamKind::Image => t.image,
        _ => t.text_muted,
    }
}

fn colored_pill(text: &str, color: u32) -> impl IntoElement {
    div()
        .flex_shrink_0()
        .px(px(10.0))
        .py(px(3.0))
        .rounded_full()
        .bg(rgba(tint(color, 0x22)))
        .border_1()
        .border_color(rgba(tint(color, 0x55)))
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(color))
        .child(text.to_string())
}

fn tab_button(
    id_str: &'static str,
    label: &str,
    is_active: bool,
    t: &Theme,
    on_click_handler: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let (bg_c, text_c) = if is_active {
        (rgba(tint(t.accent, 0x1f)), rgb(t.accent))
    } else {
        (rgb(t.bg_subtle), rgb(t.text_muted))
    };

    div()
        .px_4()
        .py(px(6.0))
        .bg(bg_c)
        .text_color(text_c)
        .rounded_md()
        .cursor_pointer()
        .hover(|s| s.text_color(rgb(t.text_white)))
        .text_sm()
        .font_weight(FontWeight::MEDIUM)
        .id(id_str)
        .child(label.to_string())
        .on_click(on_click_handler)
}

fn file_url_to_path(url: &str) -> Option<PathBuf> {
    let raw = url.strip_prefix("file://")?;
    let mut bytes_out = Vec::with_capacity(raw.len());
    let bytes = raw.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(b) = u8::from_str_radix(hex, 16) {
                    bytes_out.push(b);
                    i += 3;
                    continue;
                }
            }
        }
        bytes_out.push(bytes[i]);
        i += 1;
    }
    Some(PathBuf::from(String::from_utf8_lossy(&bytes_out).into_owned()))
}

fn main() {
    #[cfg(target_os = "freebsd")]
    if std::env::var_os("FONTCONFIG_FILE").is_none() {
        let freebsd_fontconfig = Path::new("/usr/local/etc/fonts/fonts.conf");
        if freebsd_fontconfig.exists() {
            // FreeBSD installs fontconfig under /usr/local/etc, which fontdb does not probe by default.
            std::env::set_var("FONTCONFIG_FILE", freebsd_fontconfig);
        }
    }

    let initial_path: Rc<RefCell<Option<PathBuf>>> =
        Rc::new(RefCell::new(std::env::args().nth(1).map(PathBuf::from)));
    let open_target: Rc<RefCell<Option<(Entity<AppState>, AsyncApp)>>> =
        Rc::new(RefCell::new(None));

    let pending_open = initial_path.clone();
    let open_target_cb = open_target.clone();

    let app = gpui_platform::application();
    app.on_open_urls(move |urls| {
        if let Some(path) = urls.first().and_then(|u| file_url_to_path(u)) {
            if let Some((ref view, ref mut async_cx)) = *open_target_cb.borrow_mut() {
                let _ = async_cx.update_entity(view, |state, cx| {
                    state.load_file(&path);
                    cx.notify();
                });
            } else {
                *pending_open.borrow_mut() = Some(path);
            }
        }
    });

    app.run(move |cx: &mut App| {
        register_unix_fonts(cx);
        let start_file = initial_path.borrow_mut().take();
        let bounds = Bounds::centered(None, size(px(1000.0), px(740.0)), cx);
        let task = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(gpui::TitlebarOptions {
                    title: Some(APP_NAME.into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            |_, cx| cx.new(|_| AppState::new(start_file)),
        );

        // open_window is async in gpui 0.3, so register the handle once it resolves.
        let open_target = open_target.clone();
        cx.spawn(async move |cx| {
            if let Ok(window) = task.await {
                if let Ok(view) = window.entity(cx) {
                    *open_target.borrow_mut() = Some((view, cx.clone()));
                }
            }
        })
        .detach();

        cx.activate(true);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_humanize_key() {
        assert_eq!(humanize_key("sample_rate"), "Sample Rate");
        assert_eq!(humanize_key("frame_rate"), "Frame Rate");
        assert_eq!(humanize_key("TrackTitle"), "Track Title");
        assert_eq!(humanize_key("custom_field"), "Custom Field");
    }

    #[test]
    fn test_file_url_to_path() {
        assert_eq!(
            file_url_to_path("file:///Users/test/My%20Video.mp4"),
            Some(PathBuf::from("/Users/test/My Video.mp4"))
        );
    }
}
