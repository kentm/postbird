use adw::prelude::*;
use gtk::{gdk, gio};
use std::{collections::HashMap, path::Path, process::Command, rc::Rc};

/// Use the resolved Omarchy palette, including aliases and defaults supplied for older themes.
fn palette_css(values: &str) -> Option<(adw::ColorScheme, String)> {
    let entries: HashMap<_, _> = values
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .collect();
    let color = |key: &str| {
        entries
            .get(key)
            .and_then(|value| gdk::RGBA::parse(*value).ok())
    };
    let scheme = match *entries.get("mode")? {
        "light" => adw::ColorScheme::ForceLight,
        "dark" => adw::ColorScheme::ForceDark,
        _ => return None,
    };
    let bg = color("background")?;
    let fg = color("foreground")?;
    let accent = color("accent")?;
    let sidebar = color("dark_background").unwrap_or(bg);
    let header = color("darker_background").unwrap_or(sidebar);
    let surface = color("lighter_background").unwrap_or(bg);
    let selected = color("selection").unwrap_or(accent);
    let selected_text = color("selection_foreground").unwrap_or(fg);
    let border = color("muted").unwrap_or(fg);
    let accent_text = contrasting_ink(accent);
    let css = format!(
        r#":root {{
        --window-bg-color: {bg}; --window-fg-color: {fg};
        --view-bg-color: {bg}; --view-fg-color: {fg};
        --sidebar-bg-color: {sidebar}; --sidebar-fg-color: {fg};
        --headerbar-bg-color: {header}; --headerbar-backdrop-color: {header}; --headerbar-fg-color: {fg};
        --popover-bg-color: {surface}; --popover-fg-color: {fg};
        --dialog-bg-color: {bg}; --dialog-fg-color: {fg};
        --card-bg-color: {surface}; --card-fg-color: {fg};
        --accent-bg-color: {accent}; --accent-color: {accent}; --accent-fg-color: {accent_text};
        --border-color: {border};
        --omarchy-sidebar: {sidebar}; --omarchy-selection: {selected}; --omarchy-selection-fg: {selected_text};
    }}"#
    );
    Some((scheme, css))
}

fn contrasting_ink(color: gdk::RGBA) -> &'static str {
    let linear = |c: f32| {
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let luminance = 0.2126 * linear(color.red())
        + 0.7152 * linear(color.green())
        + 0.0722 * linear(color.blue());
    if luminance > 0.179 { "#000" } else { "#fff" }
}

fn read_palette(path: &Path) -> Option<(adw::ColorScheme, String)> {
    if !path.is_file() {
        return None;
    }
    let output = Command::new("omarchy-theme-color")
        .arg("--file")
        .arg(path)
        .arg("--all")
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    palette_css(std::str::from_utf8(&output.stdout).ok()?)
}

pub fn install(app: &adw::Application) {
    let manager = app.style_manager();
    manager.set_color_scheme(adw::ColorScheme::PreferDark);
    let Some(display) = gdk::Display::default() else {
        return;
    };
    let Some(dirs) = directories::BaseDirs::new() else {
        return;
    };
    let current = dirs
        .state_dir()
        .map(|state| state.join("omarchy/current"))
        .filter(|path| path.is_dir())
        .unwrap_or_else(|| dirs.home_dir().join(".local/state/omarchy/current"));
    if !current.is_dir() {
        return;
    }

    let provider = gtk::CssProvider::new();
    // App-specific styles, including explicitly light surfaces, take precedence.
    gtk::style_context_add_provider_for_display(
        &display,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION - 1,
    );
    let colors = current.join("theme/colors.toml");
    let refresh = Rc::new(move |manager: &adw::StyleManager| {
        let palette = (!manager.is_high_contrast())
            .then(|| read_palette(&colors))
            .flatten();
        let (scheme, css) =
            palette.unwrap_or_else(|| (adw::ColorScheme::PreferDark, String::new()));
        manager.set_color_scheme(scheme);
        provider.load_from_string(&css);
    });

    // The theme directory is replaced on a switch. Its sibling generation file
    // is written after the replacement, so the monitor survives every switch.
    let generation = gio::File::for_path(current.join("theme.generation"));
    if let Ok(monitor) =
        generation.monitor_file(gio::FileMonitorFlags::NONE, gio::Cancellable::NONE)
    {
        let refresh = refresh.clone();
        let manager = manager.clone();
        monitor.connect_changed(move |_, _, _, event| {
            if matches!(
                event,
                gio::FileMonitorEvent::ChangesDoneHint | gio::FileMonitorEvent::Created
            ) {
                refresh(&manager);
            }
        });
        app.connect_shutdown(move |_| {
            monitor.cancel();
        });
    }
    refresh(&manager);
    manager.connect_high_contrast_notify(move |manager| refresh(manager));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolved_palette_controls_surfaces_and_contrast() {
        let data = "mode\tdark\nbackground\t#05182e\nforeground\t#f6dcac\naccent\t#faa968\nselection\t#134e5a";
        let (scheme, css) = palette_css(data).unwrap();
        assert_eq!(scheme, adw::ColorScheme::ForceDark);
        assert!(css.contains("--omarchy-selection: rgb(19,78,90)"));
        assert!(css.contains("--accent-fg-color: #000"));
        assert!(palette_css(&data.replace("#faa968", "invalid")).is_none());
        let (scheme, css) =
            palette_css(&data.replace("dark", "light").replace("#faa968", "#174070")).unwrap();
        assert_eq!(scheme, adw::ColorScheme::ForceLight);
        assert!(css.contains("--accent-fg-color: #fff"));
    }
}
