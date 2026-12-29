//! The pictures of the README, drawn from an invented machine. `docs/pictures.sh` turns them into PNG.

use super::tests::{GB, app, english};
use super::*;
use crate::ai::Advice;
use crate::collect::Disk;
use crate::group::{Kind, Part, Uses};
use crate::names::LocalNames;
use crate::sensors::Battery;
use ratatui::style::{Color, Modifier};
use ratatui::{Terminal, backend::TestBackend};

/// Id, MB of memory and CPU. Names and explanations come from the catalogue, as on a real machine.
const APPS: [(&str, u64, f64); 25] = [
    ("desktop:code", 3686, 4.2),
    ("desktop:google-chrome", 2560, 2.4),
    ("program:claude", 1140, 18.6),
    ("service:postgresql@18-main", 640, 1.3),
    ("kernel", 598, 0.9),
    ("desktop:slack", 512, 0.8),
    ("desktop:spotify", 431, 1.1),
    ("service:org.gnome.Shell@wayland", 282, 1.3),
    ("container:photos-cache", 210, 0.2),
    ("desktop:org.gnome.Nautilus", 164, 0.1),
    ("program:vite", 152, 1.2),
    ("program:nvim", 121, 0.0),
    ("service:docker", 96, 0.4),
    ("desktop:org.gnome.Ptyxis", 88, 0.7),
    ("service:packagekit", 74, 0.0),
    ("service:xdg-desktop-portal-gnome", 58, 0.0),
    ("service:containerd", 54, 0.1),
    ("service:NetworkManager", 47, 0.1),
    ("service:pipewire", 41, 0.6),
    ("service:systemd-journald", 36, 0.0),
    ("service:tailscaled", 33, 0.1),
    ("service:snapd", 28, 0.0),
    ("service:bluetooth", 22, 0.0),
    ("service:nginx", 18, 0.0),
    ("service:cups", 12, 0.0),
];
const LIGHT_ONES: u64 = 43;

/// Some minutes in the life of a machine that does not exist.
fn invented() -> Ui {
    let part = |key: &str, mb: u64, cpu: f64, pids: std::ops::Range<i32>| Part {
        key: key.into(),
        pids: pids.collect(),
        cpu,
        mem: mb << 20,
        ..Default::default()
    };
    let mut apps: Vec<App> = APPS.iter().map(|(id, mem, cpu)| app(id, *mem, *cpu)).collect();
    apps.extend((0..LIGHT_ONES).map(|i| app(&format!("service:light-{i}"), 1 + i % 5, 0.0)));
    for (i, app) in apps.iter_mut().enumerate() {
        app.kind = match app.id.split(':').next() {
            Some("desktop") => Kind::Desktop,
            Some("service") => Kind::Service,
            Some("container") => Kind::Container,
            Some("kernel") => Kind::Kernel,
            _ => Kind::Program,
        };
        app.age = 6 * 3600 + 12 * 60;
        let start = 9000 + i as i32 * 100;
        app.pids = (start..start + 1 + app.mem as i32 / (300 << 20)).collect();
    }
    apps[0].swap = 1600 << 20;
    apps[0].pids = (4210..4222).collect();
    apps[0].parts = vec![
        part("extension:pylance", 1790, 1.9, 4210..4211),
        part("background", 755, 1.1, 4211..4216),
        part("extension:tailwind", 471, 0.2, 4218..4219),
        part("window", 461, 0.9, 4216..4218),
        part("main", 209, 0.1, 4219..4222),
    ];
    apps[1].pids = (5100..5126).collect();
    apps[1].parts = vec![
        part("window", 1900, 1.8, 5100..5124),
        part("main", 460, 0.4, 5124..5125),
        part("graphics", 200, 0.2, 5125..5126),
    ];
    apps[2].pids = (6200..6206).collect();
    apps[2].parts = vec![
        part("folder:~/webshop", 707, 17.9, 6200..6203),
        part("folder:~/blog", 251, 0.4, 6203..6205),
        part("folder:~/recipes", 182, 0.3, 6205..6206),
    ];
    apps[2].parts[1].unused = Some(5 * 3600);
    apps[2].openers = vec!["desktop:code".into(), "desktop:org.gnome.Ptyxis".into()];
    let vim = apps.iter_mut().find(|app| app.id == "program:nvim").unwrap();
    vim.unused = Some(4 * 3600);
    let mb = |mb: f64| mb * 1048576.0;
    apps[0].uses = Uses { gpu: 3.0, gpu_mem: 214 << 20, ..Default::default() };
    apps[1].uses = Uses { net: mb(2.6), gpu: 6.0, gpu_mem: 412 << 20, ..Default::default() };
    apps[2].uses = Uses { net: mb(0.3), disk: mb(1.4), ..Default::default() };
    let editor = "/usr/share/code/code";
    let procs: Vec<Proc> = [
        (4210, 1790, 1.9, "/home/ana/.vscode/extensions/ms-python.vscode-pylance/dist/server.js --stdio"),
        (4211, 402, 0.6, "--type=utility --utility-sub-type=node.mojom.NodeService"),
        (4216, 281, 0.6, "--type=renderer --window=1"),
        (4218, 471, 0.2, "/home/ana/.vscode/extensions/bradlc.vscode-tailwindcss/dist/tailwindServer.js"),
        (4217, 180, 0.3, "--type=renderer --window=2"),
        (4212, 170, 0.3, "--type=utility --utility-sub-type=node.mojom.NodeService"),
        (4219, 141, 0.1, "--unity-launch"),
        (4213, 98, 0.1, "--type=utility --utility-sub-type=network.mojom.NetworkService"),
        (4214, 60, 0.1, "--type=utility --utility-sub-type=node.mojom.NodeService"),
        (4220, 44, 0.0, "--type=zygote"),
        (4215, 25, 0.0, "--type=utility --utility-sub-type=audio.mojom.AudioService"),
        (4221, 24, 0.0, "--type=zygote --no-zygote-sandbox"),
    ]
    .map(|(pid, mb, cpu, args)| (pid, mb, cpu, format!("{editor} {args}")))
    .into_iter()
    .chain(
        [
            (6200, 392, 17.2, "claude"),
            (6201, 214, 0.5, "node /home/ana/.npm/_npx/9833/node_modules/@playwright/mcp/cli.js"),
            (6203, 190, 0.3, "claude --continue"),
            (6205, 182, 0.3, "claude"),
            (6202, 101, 0.2, "python3 /home/ana/.local/bin/mcp-server-git --repository webshop"),
            (6204, 61, 0.1, "node /home/ana/.npm/_npx/9833/node_modules/@playwright/mcp/cli.js"),
        ]
        .map(|(pid, mb, cpu, command)| (pid, mb, cpu, command.to_string())),
    )
    .map(|(pid, mb, cpu, command)| Proc { pid, cpu, mem: mb << 20, args: vec![command], ..Default::default() })
    .collect();

    let mut ui = Ui::new(Me { pid: 1, uid: 1000 }, english());
    let usual: Vec<f64> = apps.iter().map(|app| app.cpu).collect();
    let now = Instant::now();
    const READINGS: u32 = 260;
    for i in 1..=READINGS {
        let x = f64::from(i);
        // Looks random and is always the same.
        let noise = |k: f64| ((x * 12.9898 + k * 78.233).sin() * 43758.5453).fract().abs();
        let wave = |a: f64, b: f64| (0.5 + 0.5 * (x / a).sin() * (x / b).cos()).powi(2);
        let core = |c: u32| {
            let own = f64::from(c);
            let busy = if c % 5 == 2 { 35.0 * wave(3.0 + own / 4.0, 5.0) } else { 0.0 };
            let shared = wave(7.0, 11.0) * 105.0 * (0.35 + 0.65 * noise(own + 1.0));
            (shared + 4.0 + 12.0 * noise(own + 40.0) + busy).min(100.0)
        };
        let cores: Vec<f64> = (0..16).map(core).collect();
        let gpu = if i == READINGS { 13.0 } else { 8.0 + 70.0 * wave(8.0, 13.0) * (0.6 + 0.4 * noise(92.0)) };
        let snapshot = Snapshot {
            cpu: (cores.iter().sum::<f64>() / 16.0 * 1.25).min(100.0),
            cores,
            temp: Some(58.0),
            mem_total: 32 * GB,
            mem_used: 9 * GB + (wave(40.0, 23.0) * 9.0 * GB as f64) as u64,
            swap_total: 8 * GB,
            swap_used: 21 * GB / 10,
            disk_read: wave(5.0, 3.0) * 2.4e7 * noise(90.0),
            disk_write: wave(9.0, 4.0) * 1.6e7 * (0.4 + 0.6 * noise(91.0)),
            net_in: mb(2.8),
            net_out: mb(0.2),
            net: mb(3.0),
            gpu: Some(gpu),
            gpu_mem: Some((980 << 20, 6 * GB)),
            gpu_temp: Some(50.0),
            disk_temp: Some(45.0),
            battery: Some(Battery { percent: 82.0, left: Some(11_400.0) }),
            disks: vec![
                Disk { mount: "/".into(), total: 500 * GB, used: 305 * GB },
                Disk { mount: "/home".into(), total: 900 * GB, used: 210 * GB },
            ],
            procs: procs.clone(),
            ..Default::default()
        };
        for (k, app) in apps.iter_mut().enumerate() {
            let k_own = k as f64;
            let swing = (0.3 + 1.4 * noise(k_own + 200.0)) * (0.5 + wave(4.0 + k_own, 7.0));
            app.cpu = if i == READINGS { usual[k] } else { usual[k] * swing };
        }
        ui.update(Arc::new(Reading { snapshot, apps: apps.clone() }), now);
    }
    ui.listening(HashMap::from([("program:claude".into(), vec![33965, 35035])]), now);
    let names = LocalNames::with(HashMap::new(), "en");
    ui.labels = apps.iter().map(|app| (app.id.clone(), names.label(app))).collect();
    // What the AI adds.
    for (id, name, what) in [
        ("container:photos-cache", "photos-cache", "Recent photos, ready to show again"),
        ("desktop:code/extension:pylance", "Pylance", "Python support: types and errors as you write."),
        ("desktop:code/extension:tailwind", "Tailwind CSS", "Suggests style names while you edit pages."),
    ] {
        ui.labels.insert(id.into(), Label { name: name.into(), what: what.into(), ..Default::default() });
    }
    ui
}

/// The screen as HTML, one box per character, so that every font gives the same grid.
fn html(ui: &mut Ui, width: u16, height: u16) -> String {
    let theme = Theme::exact(&ui.config.theme);
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| draw(frame, ui, &theme)).unwrap();
    let hex = |colour| match colour {
        Color::Rgb(r, g, b) => format!("#{r:02x}{g:02x}{b:02x}"),
        other => panic!("{other:?}: pictures need a theme with exact colours"),
    };
    let buffer = terminal.backend().buffer();
    let mut out = format!("<div class=screen style='background:{}'>", hex(theme.base().bg.unwrap()));
    for y in 0..height {
        out += "<p>";
        for x in 0..width {
            let cell = &buffer[(x, y)];
            let (mut text, mut back) = (hex(cell.fg), hex(cell.bg));
            if cell.modifier.contains(Modifier::REVERSED) {
                std::mem::swap(&mut text, &mut back);
            }
            let bold = if cell.modifier.contains(Modifier::BOLD) { ";font-weight:bold" } else { "" };
            let symbol = cell.symbol().replace('&', "&amp;").replace('<', "&lt;");
            out += &format!("<span style='color:{text};background:{back}{bold}'>{symbol}</span>");
        }
        out += "</p>\n";
    }
    out + "</div>\n"
}

/// The size goes in the title, for the script.
fn save(name: &str, columns: u32, screens: &[String], width: u16, height: u16) {
    let gap = 24;
    let (w, h) = (u32::from(width) * 9 + 32, u32::from(height) * 18 + 28);
    let rows = (screens.len() as u32).div_ceil(columns);
    let size = format!("{},{}", columns * (w + gap) - gap, rows * (h + gap) - gap);
    let style = format!(
        "body{{margin:0;display:grid;grid-template-columns:repeat({columns},{w}px);gap:{gap}px;background:transparent}}\
        .screen{{padding:14px 16px;border-radius:10px;font:15.5px/18px 'DejaVu Sans Mono'}}p{{margin:0;height:18px;white-space:pre}}\
        span{{display:inline-block;width:9px;height:18px;overflow:hidden;vertical-align:top;text-align:center}}"
    );
    let page =
        format!("<!doctype html><meta charset=utf-8><title>{size}</title><style>{style}</style>{}", screens.concat());
    let dir = std::env::var("PICTURES").expect("PICTURES is the folder to write to");
    std::fs::write(format!("{dir}/{name}.html"), page).unwrap();
}

#[test]
#[ignore = "writes files, see docs/pictures.sh"]
fn pictures() {
    let mut ui = invented();
    let mut one = |name: &str, view: View, theme: &str, width: u16, height: u16| {
        ui.config.theme = theme.into();
        ui.config.ai.provider = crate::config::Provider::ClaudeCli;
        // The list already shows the detail of the first one.
        ui.selected = Some(if view == View::Detail { "program:claude" } else { "desktop:code" }.into());
        ui.view = view;
        save(name, 1, &[html(&mut ui, width, height)], width, height);
    };
    let options = |theme: &str, row: usize| {
        View::Options(Choosing { row, before: Box::new(Config { theme: theme.into(), ..english() }) })
    };
    one("list", View::List, "telltop", 160, 40);
    one("detail", View::Detail, "telltop", 110, 40);
    one("menu", View::Menu(0), "telltop", 110, 32);
    one("options", options("tokyo-night", menu::THEME), "tokyo-night", 110, 32);

    let tip = |app_id: &str, advice: Advice, why: &str| Suggestion { app_id: app_id.into(), advice, why: why.into() };
    let ready = Diagnosis {
        summary:
            "The machine is fine: no program is waiting for memory or CPU. Visual Studio Code weighs the most, and \
                  half of it is Pylance, its Python support."
                .into(),
        suggestions: vec![
            tip(
                "desktop:code",
                Advice::Restart,
                "Pylance alone holds 1.7 GB. Restarting the editor gives most of it back.",
            ),
            tip("desktop:spotify", Advice::Close, "It uses 431 MB and plays nothing right now."),
        ],
    };
    let diagnosing = Diagnosing { id: 1, answer: Answer::Ready(ready), picked: 0 };
    one("diagnosis", View::Diagnosis(diagnosing), "telltop", 110, 30);

    ui.view = View::List;
    let screens = ["dracula", "nord", "gruvbox", "tokyo-night", "mono", "paper"].map(|theme| {
        ui.config.theme = theme.into();
        html(&mut ui, 96, 18)
    });
    save("themes", 2, &screens, 96, 18);
}
