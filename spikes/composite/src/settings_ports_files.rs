//! Direct choices for the Ports board and local document viewers.
use super::*;
use crate::default_browser::files::{self, Doc};
use crate::file_viewer::{Font, Kind, Preferences, Setting as S, Theme};
use Control::{Buttons, Choice, Info, Section};

type Rows = Vec<(String, Control)>;

fn switch(value: bool, hit: impl Fn(bool) -> Hit) -> Control {
    Choice(vec![("ON".into(), hit(true), value), ("OFF".into(), hit(false), !value)])
}

// Preserve a custom value from settings.json even when it falls between
// presets. The chip selected here must always match the effective value.
fn amounts<T: Copy + Ord + std::fmt::Display>(
    current: T,
    mut presets: Vec<T>,
    unit: &str,
    hit: impl Fn(T) -> Hit,
) -> Control {
    if let Err(i) = presets.binary_search(&current) {
        presets.insert(i, current);
    }
    Choice(presets.into_iter().map(|v| (format!("{v}{unit}"), hit(v), current == v)).collect())
}

pub(super) fn ports(b: &Behavior) -> Rows {
    let mut rows = vec![
        (
            "".into(),
            Info(format!(
                "Open the Ports board with {} to see which processes are listening.",
                key("P", true)
            )),
        ),
        (
            "GROUP BY".into(),
            Choice(vec![
                (
                    "ORIGIN".into(),
                    Hit::PortsGrouping(PortsGrouping::Origin),
                    b.ports_grouping == PortsGrouping::Origin,
                ),
                (
                    "PORT".into(),
                    Hit::PortsGrouping(PortsGrouping::Port),
                    b.ports_grouping == PortsGrouping::Port,
                ),
                (
                    "PROCESS".into(),
                    Hit::PortsGrouping(PortsGrouping::Process),
                    b.ports_grouping == PortsGrouping::Process,
                ),
            ]),
        ),
        ("".into(), Info("Origin groups servers started in your nus shells under Mine.".into())),
        (
            "OPEN SERVICE IN".into(),
            Choice(vec![
                ("TAB".into(), Hit::PortsOpen(PortsOpen::Tab), b.ports_open == PortsOpen::Tab),
                ("SPLIT".into(), Hit::PortsOpen(PortsOpen::Split), b.ports_open == PortsOpen::Split),
                ("PEEK".into(), Hit::PortsOpen(PortsOpen::Peek), b.ports_open == PortsOpen::Peek),
            ]),
        ),
        ("REFRESH WHILE OPEN".into(), amounts(b.ports_poll.max(1), vec![1, 5, 10], " s", Hit::PortsPoll)),
        ("".into(), Info("With the board closed, nus polls for changes every 10 seconds.".into())),
        ("NEW PORT ALERTS".into(), switch(b.ports_toast, Hit::PortsToast)),
        (
            "".into(),
            Info(format!("Press {} while the alert is visible to open the service.", key("O", true))),
        ),
        ("BOARD FILTERS".into(), Section),
    ];
    for (k, (label, shown)) in [
        ("SYSTEM SERVICES", b.ports_show_system),
        ("UDP LISTENERS", b.ports_show_udp),
        ("ACTIVE CONNECTIONS", b.ports_show_connections),
        ("DOCKER PORTS", b.ports_show_docker),
    ]
    .into_iter()
    .enumerate()
    {
        rows.push((
            label.into(),
            Choice(vec![
                ("SHOW".into(), Hit::PortsShow(k as u8, true), shown),
                ("HIDE".into(), Hit::PortsShow(k as u8, false), !shown),
            ]),
        ));
    }
    rows.extend([
        ("HIDDEN PROCESSES".into(), Buttons(vec![("RESTORE DEFAULTS".into(), icons::RELOAD, Hit::PortsHidden)])),
        ("".into(), Info(format!("{} names in the filter. Edit behavior.ports_hidden in profile/settings.json. Restoring defaults replaces the list.", b.ports_hidden.len()))),
        ("SERVER ACTIONS".into(), Section),
        ("CONFIRM BEFORE KILL".into(), Choice(vec![
            ("EXCEPT MINE".into(), Hit::PortsKill(KillConfirm::System), b.ports_kill_confirm == KillConfirm::System),
            ("ALWAYS".into(), Hit::PortsKill(KillConfirm::Always), b.ports_kill_confirm == KillConfirm::Always),
            ("NEVER".into(), Hit::PortsKill(KillConfirm::Never), b.ports_kill_confirm == KillConfirm::Never),
        ])),
        ("".into(), Info("Except Mine skips confirmation only for processes started in your nus shells.".into())),
        ("DETECT WEB SERVERS".into(), switch(b.ports_probe, Hit::PortsProbe)),
        ("".into(), Info("Probe new TCP listeners on localhost with an HTTP GET / to check status, title and framework.".into())),
        ("REMEMBER SERVERS".into(), switch(b.ports_remember, Hit::PortsRemember)),
        ("".into(), Info("Save the command and folder of stopped servers from your nus shells so you can restart them. Turning this off keeps existing entries.".into())),
        ("TUNNEL PROVIDER".into(), Choice(vec![
            ("CLOUDFLARED".into(), Hit::PortsTunnel(Tunnel::Cloudflared), b.ports_tunnel == Tunnel::Cloudflared),
            ("NGROK".into(), Hit::PortsTunnel(Tunnel::Ngrok), b.ports_tunnel == Tunnel::Ngrok),
        ])),
        ("".into(), Info("Install the selected tool before starting a tunnel. You can set per-service rules in rules.luau.".into())),
    ]);
    rows
}

fn documents(p: &Preferences) -> Rows {
    let toggle = |value: bool, setting: fn(bool) -> S| switch(value, |on| Hit::Viewer(setting(on)));
    let mut rows = vec![
        ("FORMATTED VIEWS".into(), toggle(p.enabled, S::Enabled)),
        ("".into(), Info(if p.enabled {
            "Choose how local files open in nus. Changes apply to open documents. Right-click to edit source."
        } else {
            "Local files open as source. Your format and reading choices below apply when you turn formatted views back on."
        }.into())),
    ];
    for kind in Kind::ALL {
        let (label, view, selected) = match kind {
            Kind::Markdown => ("MARKDOWN", "DOCUMENT", p.markdown),
            Kind::Json => ("JSON", "TREE", p.json),
            Kind::Csv => ("CSV / TSV", "TABLE", p.csv),
            Kind::Text => ("TEXT / LOG", "DOCUMENT", p.text),
        };
        rows.push((
            label.into(),
            Choice(vec![
                (view.into(), Hit::Viewer(S::Format(kind, true)), selected),
                ("SOURCE".into(), Hit::Viewer(S::Format(kind, false)), !selected),
            ]),
        ));
    }
    rows.extend([
        ("READING".into(), Section),
        ("DOCUMENT THEME".into(), Choice(vec![
            ("FOLLOW APP".into(), Hit::Viewer(S::Theme(Theme::Follow)), p.theme == Theme::Follow),
            ("LIGHT".into(), Hit::Viewer(S::Theme(Theme::Paper)), p.theme == Theme::Paper),
            ("DARK".into(), Hit::Viewer(S::Theme(Theme::Ink)), p.theme == Theme::Ink),
        ])),
        ("BODY FONT".into(), Choice(vec![
            ("SERIF".into(), Hit::Viewer(S::Font(Font::Serif)), p.font == Font::Serif),
            ("SANS".into(), Hit::Viewer(S::Font(Font::Sans)), p.font == Font::Sans),
            ("MONO".into(), Hit::Viewer(S::Font(Font::Mono)), p.font == Font::Mono),
        ])),
        ("TEXT SIZE".into(), amounts(p.text_size.clamp(12,28), vec![14,16,18,20,24,28], " px", |v| Hit::Viewer(S::Size(v)))),
        ("MAX PAGE WIDTH".into(), amounts(p.width.clamp(520,1600), vec![640,860,1100,1400], " px", |v| Hit::Viewer(S::Width(v)))),
        ("LINE HEIGHT".into(), amounts(p.line_height.clamp(120,220), vec![140,170,200], "%", |v| Hit::Viewer(S::LineHeight(v)))),
        ("WRAP TEXT & CODE".into(), toggle(p.wrap, S::Wrap)),
        ("MARKDOWN".into(), Section),
        ("TABLE OF CONTENTS".into(), toggle(p.contents, S::Contents)),
        ("LOCAL IMAGES".into(), toggle(p.local_images, S::LocalImages)),
        ("".into(), Info("Markdown can display local images, including files outside the document folder.".into())),
        ("REMOTE IMAGES".into(), toggle(p.remote_images, S::RemoteImages)),
        ("".into(), Info("Loading remote images in Markdown contacts the linked servers, even for documents already open.".into())),
        ("CSV & TSV".into(), Section),
        ("FIRST ROW".into(), Choice(vec![
            ("HEADERS".into(), Hit::Viewer(S::CsvHeader(true)), p.csv_header),
            ("DATA".into(), Hit::Viewer(S::CsvHeader(false)), !p.csv_header),
        ])),
        ("".into(), Info("Use the first row of CSV and TSV files as column headers or include it in the table data.".into())),
    ]);
    rows
}

fn default_apps(rows: &mut Rows, opens: [Option<bool>; 5], note: String) {
    rows.push(("SYSTEM DEFAULTS".into(), Section));
    rows.push(("".into(), Info(if cfg!(windows) {
        "Choose nus in Windows Default Apps for files you open from other apps. Check again when you return."
    } else {
        "Choose which file types open in nus from other apps. Each button changes the system default for that file type."
    }.into())));
    for (doc, status) in Doc::ALL.into_iter().zip(opens) {
        // Windows checks only the primary extension. Other extensions can
        // have separate system associations even within the same viewer.
        let label = format!("{} · .{}", doc.label(), doc.extensions()[0]);
        let action = if cfg!(windows) { "OPEN DEFAULT APPS" } else { "MAKE NUS DEFAULT" };
        rows.push((
            label,
            if status == Some(true) {
                Info("nus is the default".into())
            } else {
                Buttons(vec![(action.into(), icons::FILES, Hit::DefaultDoc(doc))])
            },
        ));
    }
    rows.push((
        "FILE ASSOCIATIONS".into(),
        Buttons(vec![("CHECK AGAIN".into(), icons::RELOAD, Hit::DefaultDocCheck)]),
    ));
    if !note.is_empty() {
        rows.push(("".into(), Info(note)));
    }
}

pub(super) fn viewers(p: &Preferences) -> Rows {
    let mut rows = documents(p);
    if !crate::private::enabled() {
        let (_, opens, note) = files::status();
        default_apps(&mut rows, opens, note);
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn selected(rows: &Rows) -> Vec<Hit> {
        rows.iter()
            .filter_map(|(label, control)| {
                let Choice(options) = control else { return None };
                let mut active = options.iter().filter(|(_, _, on)| *on);
                let hit = active.next().unwrap_or_else(|| panic!("no active value for {label}")).1;
                assert!(active.next().is_none(), "multiple active values for {label}");
                Some(hit)
            })
            .collect()
    }

    #[test]
    fn board_filters_name_the_selected_state_and_accept_custom_refresh() {
        let b = Behavior {
            ports_poll: 3,
            ports_show_system: true,
            ports_show_udp: false,
            ports_show_connections: true,
            ports_show_docker: false,
            ports_remember: false,
            ..Default::default()
        };
        let rows = ports(&b);
        let active = selected(&rows);
        for (k, shown) in [true, false, true, false].into_iter().enumerate() {
            assert!(active.contains(&Hit::PortsShow(k as u8, shown)));
        }
        assert!(active.contains(&Hit::PortsPoll(3)));
        assert!(active.contains(&Hit::PortsRemember(false)));
        assert!(rows.iter().any(|(_, c)| matches!(c, Buttons(items) if items[0].2 == Hit::PortsHidden)));
    }

    #[test]
    fn paused_viewers_retain_each_format_and_every_custom_measurement() {
        let p = Preferences {
            enabled: false,
            json: false,
            text_size: 17,
            width: 915,
            line_height: 165,
            ..Default::default()
        };
        let rows = documents(&p);
        let active = selected(&rows);
        for setting in [
            S::Enabled(false),
            S::Format(Kind::Json, false),
            S::Format(Kind::Markdown, true),
            S::Format(Kind::Csv, true),
            S::Format(Kind::Text, true),
            S::Size(17),
            S::Width(915),
            S::LineHeight(165),
        ] {
            assert!(active.contains(&Hit::Viewer(setting)), "{setting:?}");
        }
        for (label, c) in rows {
            if let Choice(opts) = c {
                for (text, hit, _) in opts {
                    let Hit::Viewer(setting) = hit else { panic!("unexpected control on {label}") };
                    if matches!(setting, S::Size(_) | S::Width(_)) {
                        assert!(text.ends_with(" px"));
                    }
                    let mut updated = p.clone();
                    updated.set(setting);
                    assert!(selected(&documents(&updated)).contains(&hit), "{setting:?}");
                }
            }
        }
    }

    #[test]
    fn file_defaults_are_actions_and_already_set_types_have_no_request() {
        let mut rows = vec![];
        default_apps(&mut rows, [Some(true), Some(false), None, None, None], String::new());
        let actions: Vec<_> = rows
            .into_iter()
            .filter_map(|(_, c)| if let Buttons(items) = c { Some(items[0].2) } else { None })
            .collect();
        assert!(!actions.contains(&Hit::DefaultDoc(Doc::Markdown)));
        assert!(actions.contains(&Hit::DefaultDoc(Doc::Pdf)));
        assert!(actions.contains(&Hit::DefaultDocCheck));
        assert!(actions.into_iter().all(App::setting_is_action));
    }
}
