//! Zusatzseiten für System, Pakete, Warteschlange und Agent.
use super::*;

impl App {
    pub(super) fn werkzeuge(&mut self, ui: &mut egui::Ui, g: &mut Shared, busy: bool, acts: &mut Actions) {
        if let Some(text) = &g.busy {
            ui.strong(text);
        }
        match self.page {
            Page::Queue => {
                page_title(ui, "Warteschlange");
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Auswahl bearbeiten").clicked() {
                        self.page = Page::Updates;
                    }
                    let count =
                        g.apps.iter().filter(|r| r.selected && r.pending()).count() + g.win_choice().count(&g.win);
                    if ui
                        .add_enabled(!busy && count > 0, egui::Button::new(format!("{count} installieren")))
                        .clicked()
                    {
                        acts.install = true;
                    }
                });
                ui.add_enabled_ui(!busy, |ui| {
                    ui.checkbox(
                        &mut self.reboot_danach,
                        "Nach dieser Installation bei Bedarf neu starten",
                    );
                    if self.reboot_danach {
                        ui.horizontal_wrapped(|ui| {
                            ui.label("Vorwarnung");
                            ui.add(
                                egui::DragValue::new(&mut self.reboot_min)
                                    .range(1..=120)
                                    .suffix(" Minuten"),
                            );
                        });
                        ui.colored_label(
                            ORANGE,
                            "Offene Programme können geschlossen werden. Änderungen vorher speichern.",
                        );
                    }
                });
                ui.separator();
                for row in &mut g.apps {
                    if !row.selected && row.state == super::super::RowState::Idle {
                        continue;
                    }
                    let status = match row.state {
                        super::super::RowState::Idle => "Ausgewählt",
                        super::super::RowState::Running => "Läuft",
                        super::super::RowState::Ok => "Fertig",
                        super::super::RowState::Failed => "Fehler",
                    };
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(&row.up.name);
                        ui.label(format!(
                            "{} · {} → {} · {status}",
                            row.up.source.label(),
                            row.up.version,
                            row.target_version()
                        ));
                        if !busy && row.selected && row.pending() && ui.small_button("Entfernen").clicked() {
                            row.selected = false;
                            row.user_choice = true;
                        }
                    });
                    if let Some(e) = &row.error {
                        ui.colored_label(ORANGE, e);
                    }
                }
                let auswahl = g.win_choice();
                for u in &g.win {
                    if (!u.optional && auswahl.regular) || auswahl.optional_ids.contains(&u.id) {
                        ui.label(format!("Windows · {}", u.title));
                    }
                }
            }
            Page::System => {
                page_title(ui, "System");
                acts.diagnose = ui
                    .add_enabled(!busy, egui::Button::new("System und Paketquellen prüfen"))
                    .clicked();
                if !g.diagnose.is_empty() {
                    ui.label(&g.diagnose);
                }
                ui.separator();
                ui.heading("Neustart");
                ui.label(if g.reboot_pending {
                    "Ein Neustart steht aus."
                } else {
                    "Kein Neustart gemeldet."
                });
                ui.horizontal_wrapped(|ui| {
                    ui.add(
                        egui::DragValue::new(&mut self.reboot_min)
                            .range(1..=120)
                            .suffix(" Minuten"),
                    );
                    if ui
                        .add_enabled(!busy && g.reboot_pending, egui::Button::new("Neustart planen"))
                        .clicked()
                    {
                        acts.reboot = true;
                    }
                    acts.abbrechen = ui
                        .add_enabled(!busy, egui::Button::new("Geplanten Neustart abbrechen"))
                        .clicked();
                });
                ui.weak("Zum Verschieben zuerst abbrechen und dann die gewünschte Vorwarnzeit wählen.");
                ui.separator();
                ui.heading("Wiederherstellung");
                if ui.button("Windows-Systemschutz öffnen").clicked() {
                    acts.schutz = true;
                }
                ui.weak("Im Systemschutz kannst du Wiederherstellungspunkte verwalten.");
            }
            Page::Packages => {
                page_title(ui, "Programme");
                ui.label("Paketversion gezielt auswählen");
                ui.horizontal_wrapped(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.paket_id)
                            .hint_text("Mozilla.Firefox oder office")
                            .desired_width(220.0),
                    );
                    ui.checkbox(&mut self.choco_id, "Chocolatey");
                    if ui
                        .add_enabled(
                            !busy && !self.paket_id.trim().is_empty(),
                            egui::Button::new("Versionen suchen"),
                        )
                        .clicked()
                    {
                        self.ziel.clear();
                        g.paket = None;
                        acts.versions = Some((self.paket_id.trim().to_owned(), self.choco_id));
                    }
                });
                if let Some((up, versions)) = &g.paket {
                    if up == &engine::package(self.paket_id.trim(), self.choco_id) {
                        if versions.is_empty() {
                            ui.label("Keine Versionen gefunden.");
                        } else {
                            egui::ComboBox::from_id_salt("paketversion")
                                .selected_text(if self.ziel.is_empty() {
                                    "Version wählen"
                                } else {
                                    &self.ziel
                                })
                                .show_ui(ui, |ui| {
                                    for v in versions {
                                        ui.selectable_value(&mut self.ziel, v.clone(), v);
                                    }
                                });
                            let admin = up.source.needs_admin() && !self.admin;
                            if admin {
                                ui.weak("Für die gezielte Chocolatey-Installation unter Info als Administrator neu starten.");
                            }
                            if !self.ziel.is_empty() {
                                ui.colored_label(ORANGE, "Eine ältere Version kann Einstellungen und Daten verändern.");
                                if ui
                                    .add_enabled(
                                        !busy && !admin,
                                        egui::Button::new(format!("{} {} jetzt installieren", up.id, self.ziel)),
                                    )
                                    .clicked()
                                {
                                    acts.ziel = Some((up.clone(), self.ziel.clone()));
                                }
                            }
                        }
                    }
                }
                ui.separator();
                ui.heading("Installierte Programme");
                acts.inventory = ui
                    .add_enabled(!busy, egui::Button::new("Windows-Programmliste laden"))
                    .clicked();
                if !g.inventar.is_empty() {
                    ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text("Name, Version oder Hersteller"));
                    let filter = self.filter.to_lowercase();
                    for line in g.inventar.iter().filter(|l| l.to_lowercase().contains(&filter)) {
                        ui.label(line);
                    }
                }
            }
            Page::Agent => {
                page_title(ui, "Update-Agent");
                ui.strong(format!(
                    "Installiert auf diesem Gerät: {} · {}",
                    self.installed.as_deref().unwrap_or("keine Installation"),
                    g.kanal.anzeige()
                ));
                acts.ota = ui
                    .add_enabled(
                        self.running_installed && !busy && !g.agent_checking,
                        egui::Button::new("Nur Agent prüfen"),
                    )
                    .clicked();
                if g.agent_checking {
                    ui.label("Suche nach neuer Version …");
                } else if let Some(e) = &g.agent_update_note {
                    ui.colored_label(ORANGE, e);
                } else if let Some(r) = &g.agent_update {
                    ui.heading(format!("Verfügbar: {}", r.version));
                    ui.label(&r.manifest.notes);
                    acts.update_agent = ui
                        .add_enabled(!busy, egui::Button::new("Herunterladen und installieren"))
                        .clicked();
                } else if g.agent_geprueft {
                    ui.label("Keine neuere freigegebene Version in diesem Kanal.");
                }
                acts.channel = g.kanal.auswahl(ui, !busy && self.running_installed);
                ui.separator();
                ui.strong("Rückkehr zur vorherigen Version");
                ui.weak(
                    "Erfordert eine passende Sicherung des letzten Selbst-Updates. Die ersetzte Version wird gesperrt.",
                );
                if self.running_installed && sys::install_dir().join("update-agent.previous.json").is_file() {
                    ui.checkbox(
                        &mut self.rollback_bestaetigt,
                        "Ich möchte die gesicherte Version wiederherstellen.",
                    );
                    if ui
                        .add_enabled(
                            !busy && self.rollback_bestaetigt,
                            egui::Button::new("Zurücksetzen und Agent neu starten"),
                        )
                        .clicked()
                    {
                        self.rollback_bestaetigt = false;
                        acts.rollback = true;
                    }
                } else {
                    ui.weak("Keine Sicherung verfügbar.");
                }
                ui.separator();
                crate::kern::ansicht::versionen(ui);
            }
            _ => {}
        }
        if !busy {
            if let Some(line) = g.log.last() {
                ui.weak(line);
            }
        }
    }

    pub(super) fn werkzeug_aktionen(&mut self, ctx: &egui::Context, acts: &mut Actions) {
        let admin = self.admin;
        if acts.ota {
            super::super::agent_pruefen(&self.s, ctx);
        }
        if acts.schutz {
            if let Err(e) = std::process::Command::new(sys::system_tool("SystemPropertiesProtection.exe")).spawn() {
                lock(&self.s).log(format!("Systemschutz: {e}"));
            }
        }
        if acts.abbrechen {
            let msg = ps::neustart_abbrechen().map_or_else(|e| e.to_string(), |_| "Neustart abgebrochen".into());
            lock(&self.s).log(msg);
        }
        if acts.rollback {
            start_job(&self.s, ctx, admin, move |s, _, _| {
                match installer::run_elevated_exe(&sys::installed_exe(), &["rollback".into()]) {
                    Ok(0) => lock(s).relaunch_installed = true,
                    Ok(code) => lock(s).log(format!("Rückkehr fehlgeschlagen (Code {code}). Details im Protokoll.")),
                    Err(e) => lock(s).log(format!("Rückkehr fehlgeschlagen: {e:#}")),
                }
            });
        }
        if acts.inventory {
            start_job(&self.s, ctx, admin, |s, c, _| {
                super::super::set_busy(s, c, "Installierte Programme werden geladen …");
                match engine::inventar() {
                    Ok(v) => {
                        let mut g = lock(s);
                        g.log(format!("{} Einträge in Windows gefunden.", v.len()));
                        g.inventar = v;
                    }
                    Err(e) => lock(s).log(format!("Programmliste: {e:#}")),
                }
            });
        }
        if acts.diagnose {
            start_job(&self.s, ctx, admin, |s, c, _| {
                super::super::set_busy(s, c, "System wird geprüft …");
                let text = engine::diagnose().unwrap_or_else(|e| format!("Diagnose fehlgeschlagen: {e:#}"));
                lock(s).diagnose = text;
            });
        }
        if let Some((id, choco)) = acts.versions.take() {
            start_job(&self.s, ctx, admin, move |s, c, _| {
                super::super::set_busy(s, c, "Versionen werden geladen …");
                let up = engine::package(&id, choco);
                match engine::pruefe_id(&id).and_then(|_| crate::win::quellen::apps::list_versions(&up)) {
                    Ok(v) => lock(s).paket = Some((up, v)),
                    Err(e) => lock(s).log(format!("Versionen: {e:#}")),
                }
            });
        }
        if let Some((up, v)) = acts.ziel.take() {
            start_job(&self.s, ctx, admin, move |s, c, a| {
                let Some(_arbeit) = super::super::acquire_work_lock(s) else {
                    return;
                };
                super::super::set_busy(s, c, &format!("Installiere {} {v} …", up.id));
                if a {
                    if let Some(msg) = crate::win::system::restore::before_updates(&Config::load().unwrap_or_default())
                    {
                        lock(s).log(msg);
                    }
                }
                match engine::ausfuehren(&up, Some(&v), true) {
                    Ok(result) => {
                        let mut g = lock(s);
                        if result == super::super::Installed::RebootRequired {
                            g.note_install_reboot();
                        }
                        g.log(format!(
                            "OK      {} {v} installiert. Für ältere Versionen bei Bedarf einen Ausschluss setzen.",
                            up.id
                        ));
                        g.paket = None;
                    }
                    Err(e) => lock(s).log(format!("Installation fehlgeschlagen: {e:#}")),
                }
            });
        }
    }
}
