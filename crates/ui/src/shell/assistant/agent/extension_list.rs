//! Read the current offline snapshot. Only enabled templates are actionable.
use super::MAX_RESULT;
use forge_extensions::Registry;

pub(super) fn describe(registry: &Registry) -> String {
    // List every installed ID before adding potentially long template menus.
    let packs = registry
        .installed()
        .map(|entry| {
            let state = if entry.enabled() {
                "enabled"
            } else if entry.damaged() {
                "disabled (damaged)"
            } else if entry.installed().is_some_and(|pack| !pack.compatible()) {
                "disabled (incompatible)"
            } else {
                "disabled"
            };
            format!("{} • {state}", entry.id())
        })
        .collect::<Vec<_>>();
    if packs.is_empty() {
        return "No installed extensions.".into();
    }
    with_templates(
        packs.join("\n"),
        registry.templates().map(|(id, t)| (id, t.name.as_str())),
    )
}

fn with_templates<'a>(
    mut output: String,
    templates: impl Iterator<Item = (&'a str, &'a str)>,
) -> String {
    for (id, name) in templates {
        let row = format!("\n{id} • template • {name}");
        if output.len() + row.len() > MAX_RESULT - 64 {
            output.push_str("\n[More templates omitted.]");
            break;
        }
        output.push_str(&row);
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_catalog_is_not_an_installation() {
        let dir = tempfile::tempdir().unwrap();
        let registry = Registry::open(dir.path()).unwrap();
        assert_eq!(describe(&registry), "No installed extensions.");
        assert!(dir.path().read_dir().unwrap().next().is_none());
    }

    #[test]
    fn long_template_menus_keep_pack_states_and_whole_names() {
        let packs = "forge.rust • enabled\nforge.python • disabled";
        let menu = std::iter::repeat_n(("forge.rust", "summary.rs"), 2000);
        let result = with_templates(packs.into(), menu);
        assert!(result.starts_with(packs));
        assert!(result.ends_with("summary.rs\n[More templates omitted.]"));
        assert!(result.len() <= MAX_RESULT);
    }
}
