//! Bethesda Strings Editor — egui/eframe front end.

use std::path::PathBuf;

fn main() {
    bs_gui::log_setup::init(&std::env::current_dir().unwrap_or_default());
    bs_gui::log_setup::info("Bethesda Strings Editor starting");
    // Non-GUI flags are handled before Qt—here, before the window is created.
    let args: Vec<String> = std::env::args().collect();
    #[cfg_attr(not(target_os = "windows"), allow(unused_variables))]
    let set_default = args.iter().any(|a| a == "--force");
    for arg in &args {
        match arg.as_str() {
            "--register-file-types" | "--install-file-associations" => {
                let exe = std::env::current_exe()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|_| "bs-gui".into());
                #[cfg(target_os = "windows")]
                let outcome = bs_gui::file_associations::install_windows(&exe, set_default)
                    .map(|n| {
                        println!("Registered {n} registry value(s) for this user.");
                        Vec::<PathBuf>::new()
                    });
                #[cfg(not(target_os = "windows"))]
                let outcome = bs_gui::file_associations::install(
                    &bs_gui::file_associations::xdg_data_home(),
                    &exe,
                )
                .inspect(|files| {
                    println!("Registered {} file(s) for this user:", files.len());
                    for f in files {
                        println!("  {}", f.display());
                    }
                });
                match outcome {
                    Ok(_files) => {
                        // Details were printed above.
                    }
                    Err(e) => {
                        eprintln!("File-association install failed: {e}");
                        std::process::exit(1);
                    }
                }
                return;
            }
            "--unregister-file-types" | "--uninstall-file-associations" => {
                #[cfg(target_os = "windows")]
                let outcome = bs_gui::file_associations::uninstall_windows();
                #[cfg(not(target_os = "windows"))]
                let outcome = bs_gui::file_associations::uninstall(
                    &bs_gui::file_associations::xdg_data_home(),
                );
                match outcome {
                    Ok(()) => println!("File associations removed."),
                    Err(e) => {
                        eprintln!("File-association removal failed: {e}");
                        std::process::exit(1);
                    }
                }
                return;
            }
            _ => {}
        }
    }

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([900.0, 560.0])
            .with_title("Bethesda Strings Editor"),
        ..Default::default()
    };
    let _ = eframe::run_native(
        "Bethesda Strings Editor",
        native_options,
        Box::new(|cc| {
            let mut app = bs_gui::EditorApp::new(cc);
            // A path on the command line opens it, like the Python app.
            if let Some(path) = args.get(1).filter(|a| !a.starts_with('-')) {
                if let Err(e) = app.open_file(&PathBuf::from(path)) {
                    eprintln!("Could not open {path}: {e}");
                }
            }
            Ok(Box::new(app))
        }),
    );
}
