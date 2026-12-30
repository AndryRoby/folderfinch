//! The sidebar as File Explorer's navigation pane has it (setting `sidebar_explorer`): Home and Gallery, the pinned folders without a
//! heading, then This PC with the drives in it, Network with the computers in it, and Linux with the distributions in it. The drives
//! open as a tree, which is the folder tree of `sidebar_tree` with other roots.
//!
//! Nothing here asks the network by itself: the computers are looked for when Network is opened, and again each time it is.

use super::*;

/// Windows' own folders behind the rows; each also gives the row its picture.
pub(crate) const GALLERY: &str = "::{E88865EA-0E1C-4E20-9AA6-EDCD0212C87C}";
pub(crate) const LINUX: &str = "::{B2B4A4D1-2754-4140-A2EB-9A76D9D7CDC6}";

/// How far the rows under an opened one stand to the right of it, as in Explorer's pane.
pub(crate) const STEP: f32 = 10.;
/// The icon's place in a row of this sidebar: the chevron needs room before it.
pub(crate) const ICON_PAD: f32 = 32.;

/// The computers on the network as they were last found.
#[derive(Default)]
pub(crate) struct State {
    net_open: bool,
    linux_open: bool,
    /// Which look at the network the rows are from: an answer of an earlier one is dropped.
    looked: u64,
    looking: bool,
    computers: Vec<(String, Location)>,
}

/// Whether the sidebar that is being built is this one. The rail and what comes out of it keep their own order of rows.
pub(crate) fn on(cx: &App) -> bool {
    cx.global::<crate::settings::Settings>().sidebar_explorer
}

impl Workspace {
    pub(super) fn explorer_gallery(&self, cur: &Location, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let name = crate::own_menu::text("Galéria", "Gallery").to_string();
        let place = Location::Shell { parsing: GALLERY.to_string(), name: name.clone() };
        let active = *cur == place;
        self.sidebar_item("sb-gallery".into(), L::Images, p.accent, name, place, active, false, None, p, cx, &["folder-pictures", "folder-images"]).into_any_element()
    }

    /// A row that opens to the rows under it: its chevron stands before the icon and is a button of its own, a click on the row goes
    /// to the place.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn explorer_root(
        &self,
        id: &'static str,
        icon: L,
        name: String,
        place: Location,
        active: bool,
        open: bool,
        p: &Palette,
        cx: &mut Context<Self>,
        toggle: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let row = self.sidebar_item(id.into(), icon, p.text_secondary, name.clone(), place, active, false, None, p, cx, &["computer", "network-workgroup"]);
        let hover = p.pressed;
        div()
            .relative()
            .flex_shrink_0()
            .child(row)
            .child(
                div().absolute().left(px(8.)).top_0().bottom_0().flex().items_center().child(
                    div()
                        .id((ElementId::from(id), "open"))
                        .role(Role::Button)
                        .aria_label(name)
                        .aria_expanded(open)
                        .size(px(18.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(4.))
                        .hover(move |d| d.bg(hover))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            // opening is not navigating
                            cx.stop_propagation();
                            toggle(this, cx);
                            cx.notify();
                        }))
                        .child(Icon::new(if open { L::ChevronDown } else { L::ChevronRight }).size(icon::XS).text_color(p.text_tertiary)),
                ),
            )
            .into_any_element()
    }

    /// A row under an opened one.
    fn explorer_leaf(&self, id: ElementId, icon: L, name: String, place: Location, cur: &Location, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let active = *cur == place;
        div().pl(px(STEP)).flex_shrink_0().child(self.sidebar_item(id, icon, p.text_secondary, name, place, active, false, None, p, cx, &["network-server"])).into_any_element()
    }

    pub(super) fn explorer_this_pc(&self, cur: &Location, open: bool, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let place = Location::Shell { parsing: rf_win::shellfolder::THIS_PC.to_string(), name: t!("Bu bilgisayar").to_string() };
        let active = cur.is_this_pc();
        self.explorer_root("sb-this-pc", L::Monitor, t!("Bu bilgisayar").to_string(), place, active, open, p, cx, |_, cx| {
            crate::settings::update(cx, |s| match s.sidebar_folded.iter().position(|k| k == "folders") {
                Some(i) => {
                    s.sidebar_folded.remove(i);
                }
                None => s.sidebar_folded.push("folders".into()),
            });
        })
    }

    /// Network and Linux, the last two of the pane. `shares` are the network places of the user's own (`Network Shortcuts`).
    pub(super) fn explorer_rest(&mut self, mut col: Stateful<Div>, cur: &Location, p: &Palette, cx: &mut Context<Self>) -> Stateful<Div> {
        let hidden = cx.global::<crate::settings::Settings>().sidebar_hidden.clone();
        let shown = |k: &str| !hidden.iter().any(|h| h == k);
        if shown("network") {
            let net = Location::Shell { parsing: rf_win::shellfolder::NETWORK.to_string(), name: t!("Ağ").to_string() };
            let (open, active) = (self.explorer_side.net_open, *cur == net);
            col = col.child(self.explorer_root("sb-net-all", L::Network, t!("Ağ").to_string(), net, active, open, p, cx, |this, cx| {
                this.explorer_side.net_open = !this.explorer_side.net_open;
                if this.explorer_side.net_open {
                    this.look_for_computers(cx);
                }
            }));
            if open {
                let shares = self.places.read(cx).network.clone();
                let rows = self.explorer_side.computers.clone();
                for (i, (name, target)) in shares.into_iter().enumerate() {
                    col = col.child(self.explorer_leaf(("sb-net", i).into(), L::Network, name, Location::Path(target), cur, p, cx));
                }
                let none = rows.is_empty();
                for (i, (name, place)) in rows.into_iter().enumerate() {
                    col = col.child(self.explorer_leaf(("sb-net-pc", i).into(), L::Monitor, name, place, cur, p, cx));
                }
                if none {
                    let says = if self.explorer_side.looking { crate::own_menu::text("Hľadajú sa počítače…", "Looking for computers…") } else { crate::own_menu::text("Nenašiel sa žiadny počítač", "No computers found") };
                    col = col.child(div().flex_shrink_0().pl(px(ICON_PAD + STEP)).py_1().text_xs().text_color(p.text_tertiary).child(says));
                }
            }
        }
        // (the distributions come with the cloud folders, read from the registry: none of them is started for this)
        let distros: Vec<(String, PathBuf)> = self
            .places
            .read(cx)
            .cloud
            .iter()
            .filter_map(|c| c.title.strip_prefix("WSL: ").map(|n| (n.to_string(), c.path.clone())))
            // (Docker's own, which Explorer does not list either)
            .filter(|(n, _)| !n.starts_with("docker-desktop"))
            .collect();
        if shown("linux") && (!distros.is_empty() || linux_folder()) {
            let linux = Location::Shell { parsing: LINUX.to_string(), name: "Linux".to_string() };
            let (open, active) = (self.explorer_side.linux_open, *cur == linux);
            col = col.child(self.explorer_root("sb-linux", L::SquareTerminal, "Linux".to_string(), linux, active, open, p, cx, |this, _| {
                this.explorer_side.linux_open = !this.explorer_side.linux_open;
            }));
            if open {
                if distros.is_empty() {
                    let says = crate::own_menu::text("Žiadna distribúcia", "No distributions");
                    col = col.child(div().flex_shrink_0().pl(px(ICON_PAD + STEP)).py_1().text_xs().text_color(p.text_tertiary).child(says));
                }
                for (i, (name, path)) in distros.into_iter().enumerate() {
                    col = col.child(self.explorer_leaf(("sb-distro", i).into(), L::SquareTerminal, name, Location::Path(path), cur, p, cx));
                }
            }
        }
        col
    }

    /// Asks Windows' Network folder which computers are there, off the interface's thread; it answers as they are found.
    fn look_for_computers(&mut self, cx: &mut Context<Self>) {
        self.explorer_side.looked += 1;
        self.explorer_side.looking = true;
        let look = self.explorer_side.looked;
        let (tx, mut found) = futures::channel::mpsc::unbounded();
        cx.background_spawn(async move {
            // (Windows goes on listening for new ones for a long time: a minute is enough, the next opening looks again)
            let began = std::time::Instant::now();
            let enough = || began.elapsed().as_secs() > 60 || tx.is_closed();
            if let Err(e) = rf_win::shellfolder::list(rf_win::shellfolder::NETWORK, &enough, &mut |b| {
                let _ = tx.unbounded_send(b);
            }) {
                log::warn!("network computers: {e:#}");
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            use futures::StreamExt;
            let mut all = Vec::new();
            // each computer is shown as it is found; those of the last look stay until the first one of this look is there
            while let Some(more) = found.next().await {
                all.extend(more);
                let mut now = computers(&all);
                now.sort_by_key(|(n, _)| n.to_lowercase());
                let go_on = this.update(cx, |this, cx| {
                    let mine = this.explorer_side.looked == look;
                    if mine && !now.is_empty() {
                        this.explorer_side.computers = now;
                        cx.notify();
                    }
                    mine
                });
                if !go_on.unwrap_or(false) {
                    return;
                }
            }
            let _ = this.update(cx, |this, cx| {
                if this.explorer_side.looked == look {
                    this.explorer_side.looking = false;
                    if computers(&all).is_empty() {
                        this.explorer_side.computers.clear();
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

/// Whether Windows has its Linux folder on the desktop (WSL is installed), as File Explorer asks before it shows the row, also with no
/// distribution in it yet. Asked once: it changes with an install of WSL.
fn linux_folder() -> bool {
    static THERE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *THERE.get_or_init(|| {
        let key = format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Desktop\NameSpace\{}", LINUX.trim_start_matches(':'));
        #[cfg(windows)]
        return windows_registry::LOCAL_MACHINE.open(&key).is_ok() || windows_registry::CURRENT_USER.open(&key).is_ok();
        #[cfg(not(windows))]
        return key.is_empty();
    })
}

/// The computers among what the Network folder lists: the printers, routers and players it also finds have no `\\name`.
fn computers(all: &[rf_win::shellfolder::ShellChild]) -> Vec<(String, Location)> {
    let mut v: Vec<(String, Location)> = Vec::new();
    for c in all {
        let Some(name) = c.parsing.strip_prefix(r"\\").filter(|n| !n.is_empty() && !n.contains('\\')) else { continue };
        if v.iter().any(|(n, _)| n.eq_ignore_ascii_case(name)) {
            continue;
        }
        v.push((name.to_string(), Location::Path(PathBuf::from(&c.parsing))));
    }
    v
}

#[cfg(test)]
mod tests {
    use super::computers;
    use rf_win::shellfolder::ShellChild;

    #[test]
    fn only_computers_are_listed_and_each_once() {
        let c = |parsing: &str| ShellChild { name: "x".into(), parsing: parsing.into(), is_folder: true, fs_path: None, size: None, modified_ms: None, created_ms: None };
        let all = [c(r"\\NAS"), c(r"::{F02C1A0D-BE21-4350-88B0-7367FC96EF3C}\Provider\router"), c(r"\\nas"), c(r"\\PC"), c(r"\\PC\share"), c(r"\\")];
        assert_eq!(computers(&all).iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["NAS", "PC"]);
    }
}
