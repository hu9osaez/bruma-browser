//! The menus of a tab and of the chip of a group.

use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadOnly, sel};
use objc2_app_kit::{
    NSControlStateValueOff, NSControlStateValueOn, NSImage, NSImageSymbolConfiguration, NSMenu,
    NSMenuItem,
};
use objc2_foundation::{NSArray, NSInteger, NSString, ns_string};

use bruma_core::lasting::Privacy;
use bruma_core::tabs::layout::Item;
use bruma_core::tabs::{Group, GroupId};

use crate::browser::command::Command;
use crate::strip::cell::chip_color;
use crate::strip::picture::Sound;
use crate::strip::{Shown, Strip};

impl Strip {
    pub fn menu_of(&self, item: Item) -> Option<Retained<NSMenu>> {
        self.ivars().offered.take();
        match item {
            Item::Tab(index) => Some(self.tab_menu(index)),
            Item::Chip(id) => self.group(id).map(|group| self.group_menu(&group)),
        }
    }

    /// For the part without tabs.
    pub fn empty_menu(&self) -> Retained<NSMenu> {
        self.ivars().offered.take();
        let menu = NSMenu::new(self.mtm());
        self.offer(&menu, &t!("menu.file.new_tab"), Command::NewTab(None));
        self.offer(
            &menu,
            &t!("menu.file.new_private_tab"),
            Command::NewPrivateTab(None),
        );
        menu.addItem(&NSMenuItem::separatorItem(self.mtm()));
        let side = self.offer(&menu, &t!("menu.view.tabs_on_side"), Command::ToggleColumn);
        side.setState(if self.is_column() {
            NSControlStateValueOn
        } else {
            NSControlStateValueOff
        });
        menu
    }

    fn tab_menu(&self, index: usize) -> Retained<NSMenu> {
        let shown = self.shown();
        let own = shown.own[index];
        let menu = NSMenu::new(self.mtm());
        if let Some(id) = own {
            self.offer(
                &menu,
                &t!("menu.tab.new_in_group"),
                Command::NewTabInGroup(id),
            );
        }
        self.offer(
            &menu,
            &t!("menu.file.new_private_tab"),
            Command::NewPrivateTab(None),
        );
        menu.addItem(&NSMenuItem::separatorItem(self.mtm()));
        let pinned = shown.is_pinned(index);
        let pin = if pinned {
            t!("menu.tab.unpin")
        } else {
            t!("menu.tab.pin")
        };
        self.offer(&menu, &pin, Command::SetPinned(index, !pinned));
        if !pinned && !shown.tabs[index].private {
            self.offer_groups(&menu, index, &shown);
        }
        menu.addItem(&NSMenuItem::separatorItem(self.mtm()));
        let duplicate = Command::DuplicateTab(Some(index));
        self.offer(&menu, &t!("menu.file.duplicate_tab"), duplicate);
        self.offer_mutes(&menu, index, &shown);
        if !shown.tabs[index].asleep {
            let stop = Command::StopSound(Some(index));
            self.offer(&menu, &t!("menu.view.stop_sound"), stop);
        }
        self.offer(&menu, &t!("menu.file.close_tab"), Command::CloseTab(index));
        menu
    }

    /// Also for a tab that is quiet or sleeps: what plays there later does as the person said.
    fn offer_mutes(&self, menu: &NSMenu, index: usize, shown: &Shown) {
        let tab = &shown.tabs[index];
        let muted = tab.sound == Sound::Muted;
        let title = if muted {
            t!("menu.tab.unmute")
        } else {
            t!("menu.tab.mute")
        };
        self.offer(menu, &title, Command::MuteTab(index, !muted));
        if let Some((host, muted)) = &tab.site {
            let title = if *muted {
                t!("menu.tab.unmute_site", site = host)
            } else {
                t!("menu.tab.mute_site", site = host)
            };
            let privacy = if tab.private {
                Privacy::Private
            } else {
                Privacy::Normal
            };
            let command = Command::MuteSite(privacy, host.clone(), !muted);
            self.offer(menu, &title, command);
        }
    }

    /// What a private tab does not have.
    fn offer_groups(&self, menu: &NSMenu, index: usize, shown: &Shown) {
        let own = shown.own[index];
        self.offer(menu, &t!("menu.tab.new_group"), Command::GroupTab(index));
        let others: Vec<_> = shown.groups.iter().filter(|g| Some(g.id) != own).collect();
        if !others.is_empty() {
            let list = NSMenu::new(self.mtm());
            for group in others {
                let name = match group.look.name.trim() {
                    "" => t!("menu.tab.unnamed_group"),
                    name => name.into(),
                };
                let item = self.offer(&list, &name, Command::JoinGroup(index, group.id));
                item.setImage(dot(group).as_deref());
            }
            let holder = NSMenuItem::new(self.mtm());
            holder.setTitle(&say!("menu.tab.join_group"));
            holder.setSubmenu(Some(&list));
            menu.addItem(&holder);
        }
        if own.is_some() {
            self.offer(
                menu,
                &t!("menu.tab.leave_group"),
                Command::LeaveGroup(index),
            );
        }
    }

    fn group_menu(&self, group: &Group) -> Retained<NSMenu> {
        let id = group.id;
        let menu = NSMenu::new(self.mtm());
        let toggle = if group.look.collapsed {
            t!("menu.tab.show_tabs")
        } else {
            t!("menu.tab.hide_tabs")
        };
        for (title, command) in [
            (t!("menu.tab.new_in_group"), Command::NewTabInGroup(id)),
            (t!("menu.tab.edit_group"), Command::EditGroup(id)),
            (toggle, Command::ToggleGroup(id)),
        ] {
            self.offer(&menu, &title, command);
        }
        menu.addItem(&NSMenuItem::separatorItem(self.mtm()));
        self.offer(&menu, &t!("menu.tab.ungroup"), Command::Ungroup(id));
        self.offer(&menu, &t!("menu.tab.close_group"), Command::CloseGroup(id));
        menu
    }

    fn offer(&self, menu: &NSMenu, title: &str, command: Command) -> Retained<NSMenuItem> {
        let mut offered = self.ivars().offered.borrow_mut();
        let item = NSMenuItem::new(self.mtm());
        item.setTitle(&NSString::from_str(title));
        item.setTag(offered.len() as NSInteger);
        // SAFETY: the strip implements the action.
        unsafe {
            item.setTarget(Some(self));
            item.setAction(Some(sel!(runMenuItem:)));
        }
        menu.addItem(&item);
        offered.push(command);
        item
    }

    /// Runs what an item of the last menu does. A new group asks for its name at once.
    pub fn run_offered(&self, tag: usize) {
        let Some(command) = self.ivars().offered.borrow().get(tag).cloned() else {
            return;
        };
        let ids = |strip: &Self| -> Vec<GroupId> {
            let groups = strip.shown().groups;
            groups.iter().map(|group| group.id).collect()
        };
        let before = ids(self);
        let makes_group = matches!(command, Command::GroupTab(_));
        self.run(command);
        let new = ids(self).into_iter().find(|id| !before.contains(id));
        if let Some(id) = new.filter(|_| makes_group) {
            self.run(Command::EditGroup(id));
        }
    }
}

/// The color of a group, for a menu.
fn dot(group: &Group) -> Option<Retained<NSImage>> {
    let symbol = ns_string!("circle.fill");
    let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(symbol, None)?;
    let colors = NSArray::from_retained_slice(&[chip_color(group.look.color)]);
    let palette = NSImageSymbolConfiguration::configurationWithPaletteColors(&colors);
    image.imageWithSymbolConfiguration(&palette)
}
