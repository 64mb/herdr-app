use super::*;

pub(super) fn header_height() -> Pixels {
    settings::z(30.)
}

pub(super) struct Tool {
    pub name: String,
    pub icon: &'static str,
    data: &'static [u8],
}

macro_rules! tool {
    ($name:expr, $path:literal) => {
        Tool {
            name: $name.into(),
            icon: $path,
            data: include_bytes!(concat!("../../defaults/", $path)),
        }
    };
}

pub(super) fn program(key: &str, name: &str, icon: &str) -> Value {
    json!({"key":key, "name":name, "icon":icon, "tint":true, "tile":null, "color":null, "agent":false, "shell":false})
}

pub(super) fn identify(name: &str, props: &Value) -> Tool {
    let id = match name {
        "entity-form" => props
            .pointer("/entity/provider")
            .and_then(Value::as_str)
            .unwrap_or(name),
        "work-items" => props["provider"].as_str().unwrap_or("tracker"),
        _ => name,
    };
    match id {
        "tracker" => tool!("Tracker", "icons/tracker.svg"),
        "sourcecraft" => tool!("SourceCraft", "icons/sourcecraft.svg"),
        "github" => tool!("GitHub", "icons/gh.svg"),
        "docker-output" | "docker" => tool!("Docker", "icons/docker.svg"),
        "git-diff" => tool!("Git Diff Viewer", "mods/workspace-chrome/git-compare.svg"),
        "git-panel" | "git-graph" => tool!("Git", "icons/git.svg"),
        "files" | "files-tabs" => tool!("Files", "mods/workspace-chrome/files.svg"),
        "file-editor" => tool!("File Editor", "mods/workspace-chrome/square-pen.svg"),
        "changes" | "changes-edited" | "changes-tabs" => tool!("Changes", "icons/git.svg"),
        "machine-add" => tool!("Machines", "mods/workspace-chrome/server.svg"),
        "sidebar-appearance" => tool!("Sidebar Appearance", "mods/workspace-chrome/settings.svg"),
        "worktree" => tool!("Worktree", "mods/workspace-chrome/branch.svg"),
        "picker" => tool!("Search", "mods/workspace-chrome/search.svg"),
        "prompt" => tool!("Herdr", "mods/workspace-chrome/square-pen.svg"),
        "confirm" => tool!("Herdr", "mods/workspace-chrome/circle-check.svg"),
        _ => {
            let label = name
                .split(['-', '_'])
                .filter_map(|word| {
                    let mut chars = word.chars();
                    Some(format!(
                        "{}{}",
                        chars.next()?.to_uppercase(),
                        chars.as_str()
                    ))
                })
                .collect::<Vec<_>>()
                .join(" ");
            tool!(label, "mods/workspace-chrome/layers.svg")
        }
    }
}

impl Tool {
    pub fn header(self) -> Div {
        div()
            .flex()
            .flex_none()
            .items_center()
            .h(header_height())
            .px(settings::z(10.))
            .gap(settings::z(7.))
            .bg(c("chrome"))
            .border_b_1()
            .border_color(c("border"))
            .text_color(c("foreground"))
            .text_size(settings::z(12.))
            .overflow_hidden()
            .child(
                svg()
                    .data(self.data)
                    .size(settings::z(15.))
                    .flex_none()
                    .text_color(c("muted")),
            )
            .child(self.name)
    }
}

#[cfg(test)]
mod tests {
    use super::{identify, json};
    #[test]
    fn pane_tool_names_follow_the_provider() {
        for (provider, label) in [
            ("tracker", "Tracker"),
            ("sourcecraft", "SourceCraft"),
            ("github", "GitHub"),
        ] {
            let tool = identify("entity-form", &json!({"entity":{"provider":provider}}));
            assert_eq!(tool.name, label);
            if provider != "github" {
                assert_eq!(tool.icon, format!("icons/{provider}.svg"));
                assert_eq!(
                    identify("work-items", &json!({"provider":provider})).icon,
                    tool.icon
                );
            }
            assert!(!tool.data.is_empty());
        }
        assert_eq!(
            identify("docker-output", &json!({"type":"inspect"})).name,
            "Docker"
        );
        assert_eq!(identify("git-diff", &json!({})).name, "Git Diff Viewer");
        assert_eq!(
            identify("other-tool", &json!({"provider":"github"})).name,
            "Other Tool"
        );
    }
}
