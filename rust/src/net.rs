//! Menu > Network, as c/network.c: Wi-Fi, the VPN, ad blocking, Bluetooth, airplane mode and the
//! news sync, on buttons. The work is done by the image's own tools (nixos/network.nix):
//! sant_wifi, sant_sync, bluetoothctl, and /run/sant_os/vpn_request. Slow things run as one
//! background job; the screen keeps going and says when it ends.

use super::{App, View};
use crate::term::{Key, BOLD, DIM, REV};
use std::io::Write;
use std::process::{Child, Command, Stdio};
use std::time::Instant;

#[derive(Clone, Default)]
struct WNet { name: String, sec: String, bars: usize, known: bool, cur: bool }
#[derive(Clone, Default)]
struct BtDev { addr: String, name: String, paired: bool, conn: bool }

const KB: [[&str; 4]; 3] = [
    ["1234567890-=", "qwertyuiop[]", "asdfghjkl;'#", "zxcvbnm,./!?"],
    ["1234567890_+", "QWERTYUIOP{}", "ASDFGHJKL:\"~", "ZXCVBNM<>\\@$"],
    ["!@#$%^&*()_+", "`~|\\{}[]<>/?", "\"':;,.=-+*&%", "€£¥§°±·•…¿¡ "],
];
const KB_ACT: [&str; 4] = ["shift", "space", "delete", "done"];
const ROWS: [&str; 6] = ["Wi-Fi", "VPN", "Ad blocking", "Bluetooth", "Airplane mode", "News"];
const R_WIFI: usize = 0;
const R_VPN: usize = 1;
const R_BT: usize = 3;
const R_AIR: usize = 4;
const R_NEWS: usize = 5;

#[derive(Default)]
pub struct Net {
    have: Option<bool>,
    row: usize, wsel: usize, bsel: usize,
    power: String, state: String, name: String, vpn: String, bt_on: bool,
    nets: Vec<WNet>, bts: Vec<BtDev>,
    last: Option<Instant>,
    job: Option<(Child, String, u8)>, // the process, what it is, what to refresh after (1 Wi-Fi, 2 Bluetooth, 3 news)
    kset: usize, kr: usize, kc: usize, kshow: bool, ktext: String, kfor: String,
}

fn run_out(cmd: &str) -> String {
    Command::new("sh").arg("-c").arg(cmd).stderr(Stdio::null()).output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
}

fn shq(s: &str) -> String { format!("'{}'", s.replace('\'', "'\\''")) }

impl App {
    fn have_net(&mut self) -> bool {
        *self.net.have.get_or_insert_with(|| run_out("command -v sant_wifi").trim().len() > 0)
    }

    fn job_start(&mut self, what: &str, cmd: &str, input: Option<&str>, refresh: u8) {
        if let Some((_, w, _)) = &self.net.job { self.msg = format!("Still busy: {}", w); return; }
        let child = Command::new("sh").arg("-c").arg(cmd).stdin(Stdio::piped()).stdout(Stdio::piped())
            .stderr(Stdio::piped()).spawn();
        match child {
            Ok(mut c) => {
                if let Some(mut i) = c.stdin.take() { if let Some(t) = input { let _ = writeln!(i, "{}", t); } }
                self.net.job = Some((c, what.into(), refresh));
                self.msg = format!("{}…", what);
            }
            Err(e) => self.msg = format!("{}: {}", what, e),
        }
    }

    /// Call often. True when a news sync has just ended (new books on the card).
    pub(super) fn network_tick(&mut self) -> bool {
        let done = match self.net.job.as_mut() { Some((c, _, _)) => matches!(c.try_wait(), Ok(Some(_))), None => false };
        if !done { return false; }
        let (c, what, refresh) = self.net.job.take().unwrap();
        let out = c.wait_with_output();
        let (ok, text) = match out {
            Ok(o) => (o.status.success(), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))),
            Err(_) => (false, String::new()),
        };
        let last = text.lines().filter(|l| !l.trim().is_empty()).last().unwrap_or("").trim().to_string();
        self.msg = format!("{}: {}", what, if !last.is_empty() { last } else if ok { "done".into() } else { "did not work".into() });
        match refresh { 1 => self.wifi_list(), 2 => self.bt_list(), _ => {} }
        if refresh != 3 { self.net_status(true); }
        refresh == 3
    }

    fn net_status(&mut self, force: bool) {
        if !self.have_net() || (!force && self.net.last.map_or(false, |t| t.elapsed().as_millis() < 3000)) { return; }
        self.net.last = Some(Instant::now());
        for l in run_out("sant_wifi status").lines() {
            let Some((k, v)) = l.split_once('\t') else { continue };
            match k {
                "power" => self.net.power = v.into(),
                "state" => self.net.state = v.into(),
                "network" => self.net.name = v.into(),
                "vpn" => self.net.vpn = v.replace('\t', " "),
                _ => {}
            }
        }
        self.net.bt_on = run_out("bluetoothctl show").contains("Powered: yes");
    }

    fn wifi_list(&mut self) {
        self.net.nets = run_out("sant_wifi list").lines().filter_map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            (f.len() >= 5 && !f[0].is_empty()).then(|| WNet { name: f[0].into(), sec: f[1].into(),
                bars: f[2].parse().unwrap_or(0), known: f[3] == "1", cur: f[4] == "1" })
        }).take(64).collect();
        self.net.wsel = self.net.wsel.min(self.net.nets.len().saturating_sub(1));
    }

    fn bt_list(&mut self) {
        let out = run_out("bluetoothctl devices; echo ==; bluetoothctl devices Paired; echo ==; bluetoothctl devices Connected");
        let mut v: Vec<BtDev> = Vec::new();
        let mut part = 0;
        for l in out.lines() {
            if l == "==" { part += 1; continue; }
            let Some(rest) = l.strip_prefix("Device ") else { continue };
            let (addr, name) = rest.split_once(' ').unwrap_or((rest, ""));
            let i = match v.iter().position(|d| d.addr == addr) {
                Some(i) => i,
                None if part == 0 && v.len() < 32 => { v.push(BtDev { addr: addr.into(), name: name.into(), ..Default::default() }); v.len() - 1 }
                None => continue,
            };
            if part == 1 { v[i].paired = true; }
            if part == 2 { v[i].conn = true; }
        }
        self.net.bts = v;
        self.net.bsel = self.net.bsel.min(self.net.bts.len().saturating_sub(1));
    }

    pub(super) fn network_open(&mut self) { self.net.row = 0; self.view = View::Network; self.net_status(true); }

    pub(super) fn network_draw(&mut self) {
        match self.view {
            View::Network => self.draw_network(),
            View::Wifi => self.draw_wifi(),
            View::Keys => self.draw_keys(),
            _ => self.draw_bt(),
        }
    }

    pub(super) fn network_key(&mut self, k: Key) {
        match self.view {
            View::Network => self.menu_key(k),
            View::Wifi => self.wifi_key(k),
            View::Keys => self.keys_key(k),
            _ => self.bt_key(k),
        }
    }

    fn net_row(&mut self, y: i64, r: usize, value: &str, note: &str) {
        let on = r == self.net.row;
        self.put(y, 4, ROWS[r], if on { BOLD } else { 0 });
        self.put(y, 20, &format!(" {} ", value), if on { REV | BOLD } else { 0 });
        if !note.is_empty() { let n = crate::text::clip(note, (self.w - 24).max(2) as usize); self.put(y + 1, 21, &n, DIM); }
    }

    fn draw_network(&mut self) {
        self.draw_frame();
        self.put(3, 3, "Network", BOLD);
        if !self.have_net() {
            self.put(5, 4, "This image has no networking (sant_os.network.enable is off).", DIM);
            return self.draw_msg("[B] Back", "");
        }
        self.net_status(false);
        let on = self.net.power == "on";
        let w = if on { format!("on{}{}", if self.net.name.is_empty() { "" } else { ", " }, self.net.name) } else { "off".into() };
        let state = self.net.state.clone();
        self.net_row(5, R_WIFI, &w, if on { &state } else { "Off until you turn it on. A news sync turns it on, then off." });
        let vpn = self.net.vpn.clone();
        let (vw, vn) = if vpn.starts_with("up") { ("on, kill switch", vpn.get(3..).unwrap_or("").to_string()) }
            else if vpn.is_empty() || vpn.starts_with("none") { ("not set up", "Put your provider's WireGuard .conf at the root of the card, then press A.".to_string()) }
            else { ("trouble", vpn.clone()) };
        self.net_row(7, R_VPN, vw, &vn);
        self.net_row(9, 2, "on", "Ads, trackers and malware blocked (built in).");
        let bt = if self.net.bt_on { "on" } else { "off" };
        self.net_row(11, R_BT, bt, "Headphones, keyboards: A to pair.");
        self.net_row(13, R_AIR, "turn all off", "Wi-Fi and Bluetooth off.");
        self.net_row(15, R_NEWS, "sync now", "New posts from feeds.opml become books on their day.");
        if let Some((_, w, _)) = &self.net.job { let w = w.clone(); self.put(self.h - 4, 4, &w, DIM); }
        const HELP: [&str; 6] = ["[←→] On/off  [A] Networks  [B] Back", "[A] Look for a VPN file on the card  [B] Back",
            "[B] Back", "[←→] On/off  [A] Devices  [B] Back", "[A] All off  [B] Back", "[A] Sync now  [B] Back"];
        self.draw_msg(HELP[self.net.row], "");
    }

    fn menu_key(&mut self, k: Key) {
        if k == Key::Back { self.view = View::Settings; return; }
        if !self.have_net() { return; }
        match (k, self.net.row) {
            (Key::Up, _) => self.net.row = self.net.row.saturating_sub(1),
            (Key::Down, _) => self.net.row = (self.net.row + 1).min(ROWS.len() - 1),
            (Key::Left | Key::Right, R_WIFI) => if k == Key::Right { self.job_start("Wi-Fi on", "sant_wifi on", None, 0) }
                else { self.job_start("Wi-Fi off", "sant_wifi off", None, 0) },
            (Key::Left | Key::Right, R_BT) => if k == Key::Right { self.job_start("Bluetooth on", "bluetoothctl power on", None, 0) }
                else { self.job_start("Bluetooth off", "bluetoothctl power off", None, 0) },
            (Key::Enter, R_WIFI) => {
                if self.net.power != "on" { self.job_start("Wi-Fi on", "sant_wifi on && sleep 2 && sant_wifi scan && sleep 3", None, 1) }
                else { self.wifi_list() }
                self.view = View::Wifi;
            }
            (Key::Enter, R_VPN) => {
                self.msg = match std::fs::write("/run/sant_os/vpn_request", "look\n") {
                    Ok(()) => "Looking for a VPN file on the card…".into(),
                    Err(_) => "Could not ask for the VPN.".into(),
                };
                self.net.last = None;
            }
            (Key::Enter, R_BT) => {
                self.job_start("Looking for devices", "bluetoothctl power on && bluetoothctl --timeout 8 scan on", None, 2);
                self.bt_list();
                self.view = View::Bt;
            }
            (Key::Enter, R_AIR) => self.job_start("Airplane mode", "sant_wifi off; bluetoothctl power off", None, 0),
            (Key::Enter, R_NEWS) => self.job_start("News sync", "sant_sync", None, 3),
            _ => {}
        }
    }

    fn draw_wifi(&mut self) {
        self.draw_frame();
        self.put(3, 3, "Wi-Fi", BOLD);
        let v = if self.net.vpn.starts_with("up") { "VPN on, kill switch on" } else { "VPN not on: nothing gets out" };
        self.put(3, 20, v, DIM);
        if self.net.nets.is_empty() {
            let t = if self.net.job.is_some() { "Looking for networks…" } else { "No networks found. Y looks again." };
            self.put(5, 4, t, DIM);
        }
        const BARS: [&str; 5] = ["▂___", "▂___", "▂▄__", "▂▄▆_", "▂▄▆█"];
        let top = self.net.wsel.saturating_sub((self.h - 12).max(0) as usize);
        let nets = self.net.nets.clone();
        for (y, (i, n)) in (5..self.h - 5).zip(nets.iter().enumerate().skip(top)) {
            let name: String = n.name.chars().take(28).collect();
            let t = format!("{} {:<28} {}  {}", if n.cur { "●" } else { " " }, name, BARS[n.bars.min(4)],
                if n.known { "saved" } else if n.sec == "open" { "open" } else { "locked" });
            self.put(y, 4, &t, if i == self.net.wsel { REV | BOLD } else { 0 });
        }
        self.draw_msg("[A] Join  [X] Forget  [Y] Look again  [B] Back", "");
    }

    fn wifi_key(&mut self, k: Key) {
        let n = self.net.nets.len();
        match k {
            Key::Back => self.view = View::Network,
            Key::Up => self.net.wsel = self.net.wsel.saturating_sub(1),
            Key::Down => self.net.wsel = (self.net.wsel + 1).min(n.saturating_sub(1)),
            Key::Y => self.job_start("Looking for networks", "sant_wifi scan && sleep 3", None, 1),
            Key::X if n > 0 && self.net.nets[self.net.wsel].known => {
                let c = format!("sant_wifi forget {}", shq(&self.net.nets[self.net.wsel].name));
                self.job_start("Forgetting", &c, None, 1);
            }
            Key::Enter if n > 0 => {
                let w = self.net.nets[self.net.wsel].clone();
                if w.known || w.sec == "open" {
                    self.job_start("Joining", &format!("sant_wifi connect {} </dev/null", shq(&w.name)), None, 1);
                } else { // a password, on the on-screen keyboard
                    self.net.kfor = w.name; self.net.ktext.clear();
                    self.net.kset = 0; self.net.kr = 1; self.net.kc = 0; self.net.kshow = false;
                    self.view = View::Keys;
                }
            }
            _ => {}
        }
    }

    fn draw_keys(&mut self) {
        self.draw_frame();
        let t = format!("Password for {}", self.net.kfor);
        self.put(3, 4, &t, BOLD);
        let shown = if self.net.kshow { self.net.ktext.clone() } else { "•".repeat(self.net.ktext.chars().count()) };
        self.put(5, 4, &format!("[ {}_", shown), 0);
        self.put(5, self.w - 6, "]", 0);
        self.put(6, 4, if self.net.kshow { "Y hides the password" } else { "Y shows the password" }, DIM);
        let x0 = (self.w - 23) / 2;
        for r in 0..4 {
            for (c, ch) in KB[self.net.kset][r].chars().enumerate() {
                let on = r == self.net.kr && c == self.net.kc;
                self.put(9 + r as i64 * 2, x0 + c as i64 * 2, &ch.to_string(), if on { REV | BOLD } else { 0 });
            }
        }
        let mut x = x0 - 2;
        for (a, name) in KB_ACT.iter().enumerate() {
            let l = format!("[{}]", name);
            self.put(17, x, &l, if self.net.kr == 4 && self.net.kc == a { REV | BOLD } else { DIM });
            x += l.chars().count() as i64 + 2;
        }
        self.draw_msg("[A] Type  [B] Delete  [L1] Shift  [Y] Show  [Start] Join", "");
    }

    fn keys_done(&mut self) {
        let c = format!("sant_wifi connect {}", shq(&self.net.kfor));
        let pass = std::mem::take(&mut self.net.ktext);
        self.job_start("Joining", &c, Some(&pass), 1);
        self.view = View::Wifi;
    }

    pub(super) fn keys_key(&mut self, k: Key) {
        let n = &mut self.net;
        let cols = if n.kr == 4 { 4 } else { 12 };
        match k {
            Key::Left => n.kc = (n.kc + cols - 1) % cols,
            Key::Right => n.kc = (n.kc + 1) % cols,
            Key::Up => { n.kr = (n.kr + 4) % 5; if n.kr == 4 { n.kc = n.kc.min(3); } }
            Key::Down => { n.kr = (n.kr + 1) % 5; if n.kr == 4 { n.kc = n.kc.min(3); } }
            Key::PgUp => n.kset = (n.kset + 1) % 3,
            Key::Y => n.kshow = !n.kshow,
            Key::Home => self.keys_done(),
            Key::Back => { if n.ktext.pop().is_none() { self.view = View::Wifi; } }
            Key::Enter if n.kr == 4 => match n.kc {
                0 => n.kset = (n.kset + 1) % 3,
                1 => if n.ktext.chars().count() < 120 { n.ktext.push(' ') },
                2 => { n.ktext.pop(); }
                _ => self.keys_done(),
            },
            Key::Enter => {
                if let Some(ch) = KB[n.kset][n.kr].chars().nth(n.kc) { if n.ktext.chars().count() < 120 { n.ktext.push(ch); } }
            }
            _ => {}
        }
    }

    fn draw_bt(&mut self) {
        self.draw_frame();
        self.put(3, 3, "Bluetooth", BOLD);
        let on = if self.net.bt_on { "on" } else { "off" };
        self.put(3, 20, on, DIM);
        if self.net.bts.is_empty() {
            let t = if self.net.job.is_some() { "Looking for devices… put yours in pairing mode." } else { "Nothing found. Y looks again." };
            self.put(5, 4, t, DIM);
        }
        let bts = self.net.bts.clone();
        for (y, (i, d)) in (5..self.h - 5).zip(bts.iter().enumerate()) {
            let name: String = (if d.name.is_empty() { &d.addr } else { &d.name }).chars().take(36).collect();
            let t = format!("{} {:<36} {}", if d.conn { "●" } else { " " }, name,
                if d.conn { "connected" } else if d.paired { "paired" } else { "" });
            self.put(y, 4, &t, if i == self.net.bsel { REV | BOLD } else { 0 });
        }
        self.draw_msg("[A] Pair and connect  [X] Forget  [Y] Look again  [B] Back", "");
    }

    fn bt_key(&mut self, k: Key) {
        let n = self.net.bts.len();
        match k {
            Key::Back => self.view = View::Network,
            Key::Up => self.net.bsel = self.net.bsel.saturating_sub(1),
            Key::Down => self.net.bsel = (self.net.bsel + 1).min(n.saturating_sub(1)),
            Key::Y => self.job_start("Looking for devices", "bluetoothctl --timeout 8 scan on", None, 2),
            Key::X if n > 0 => { let c = format!("bluetoothctl remove {}", self.net.bts[self.net.bsel].addr); self.job_start("Forgetting", &c, None, 2) }
            Key::Enter if n > 0 => {
                let d = self.net.bts[self.net.bsel].clone();
                let a = &d.addr;
                let c = if d.paired { format!("bluetoothctl connect {}", a) }
                    else { format!("bluetoothctl --timeout 20 pair {a} && bluetoothctl trust {a} && bluetoothctl connect {a}") };
                self.job_start(if d.paired { "Connecting" } else { "Pairing" }, &c, None, 2);
            }
            _ => {}
        }
    }
}
