//! Help -> Donate dialog listing all official repository wallet addresses with copy buttons.
use super::{WizApp, theme};
use eframe::egui::{self, CornerRadius, FontFamily, Margin, RichText, Stroke};

pub(super) const REPO_URL: &str = "https://github.com/KiaroSama/Numera-Wiz";

const WALLETS: &[(&str, &str, &str)] = &[
    (
        "Bitcoin (BTC)",
        "Bitcoin",
        "bc1qmth5m03pu5hujw5xw5jmywam3jj3sqwqupesdt",
    ),
    (
        "USDT / BNB / USDC",
        "BEP20",
        "0x0Bd0BA443a8B9cf15922bf7f0Bb0a4b495fD06Ef",
    ),
    (
        "USDT / TRX / USDC",
        "TRC20",
        "TWBA3xFTqgZAeAYMxqo85xWnzvty3DcAhw",
    ),
    (
        "Ethereum (ETH)",
        "ERC20",
        "0x0Bd0BA443a8B9cf15922bf7f0Bb0a4b495fD06Ef",
    ),
    (
        "TON",
        "TON",
        "UQCN8Umo_OfOWqImZetQsrNStPcmLkMAKajFyiCOhso23NDb",
    ),
    (
        "Litecoin (LTC)",
        "LTC",
        "ltc1qntqnnrunadurnw4cshv3qgspywrueyyeyngwuy",
    ),
    (
        "Solana (SOL)",
        "Solana",
        "7B2wkczUjmkDhETwQuknBL8sUsbuV7nErxc317TmQuwR",
    ),
    (
        "Polygon (POL)",
        "Polygon",
        "0x0Bd0BA443a8B9cf15922bf7f0Bb0a4b495fD06Ef",
    ),
];

impl WizApp {
    pub(super) fn present_donate_dialog(&mut self, ctx: &egui::Context) {
        if !self.donate_open {
            return;
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.donate_open = false;
            return;
        }
        let t = self.current_tokens();
        let mut open = self.donate_open;
        let mut close_now = false;
        egui::Window::new("Support Numera Wiz")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .fixed_size(egui::vec2(620.0, 440.0))
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .frame(
                egui::Frame::NONE
                    .fill(t.card_bg)
                    .stroke(Stroke::new(1.0, t.border))
                    .corner_radius(CornerRadius::same(t.radius_md))
                    .inner_margin(Margin::same(18)),
            )
            .show(ctx, |ui| {
                ui.label(
                    RichText::new("Support development")
                        .size(t.font_size + 4.0)
                        .family(FontFamily::Name("Bold".into()))
                        .color(t.text),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new("If this project helps you, donations are appreciated.")
                        .size(t.font_size - 0.5)
                        .color(t.text_dim),
                );
                ui.add_space(10.0);

                egui::ScrollArea::vertical()
                    .id_salt("donate-wallets-scroll")
                    .max_height(290.0)
                    .show(ui, |ui| {
                        for (idx, (currency, network, address)) in WALLETS.iter().enumerate() {
                            egui::Frame::NONE
                                .fill(t.field_bg)
                                .stroke(Stroke::new(1.0, t.border_subtle))
                                .corner_radius(CornerRadius::same(t.radius_sm))
                                .inner_margin(Margin::symmetric(10, 7))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(*currency)
                                                .size(t.font_size - 0.5)
                                                .family(FontFamily::Name("SemiBold".into()))
                                                .color(t.text),
                                        );
                                        theme::status_pill(ui, t, network, theme::Tone::Info);
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                let copied = self.copied_wallet == Some(idx);
                                                let label =
                                                    if copied { "Copied" } else { "Copy address" };
                                                let btn = ui
                                                    .add(
                                                        egui::Button::new(
                                                            RichText::new(label)
                                                                .size(t.font_size - 1.5)
                                                                .color(if copied {
                                                                    t.on_accent
                                                                } else {
                                                                    t.text
                                                                }),
                                                        )
                                                        .fill(if copied {
                                                            t.success
                                                        } else {
                                                            t.elevated_bg
                                                        })
                                                        .corner_radius(CornerRadius::same(
                                                            t.radius_sm,
                                                        )),
                                                    )
                                                    .on_hover_cursor(
                                                        egui::CursorIcon::PointingHand,
                                                    );
                                                if btn.clicked() {
                                                    ctx.copy_text((*address).to_owned());
                                                    self.copied_wallet = Some(idx);
                                                    self.status =
                                                        format!("Copied {network} wallet address");
                                                }
                                            },
                                        );
                                    });
                                    ui.add_space(2.0);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(*address)
                                                .size(t.font_size - 1.5)
                                                .family(FontFamily::Monospace)
                                                .color(t.text_dim),
                                        )
                                        .selectable(true),
                                    );
                                });
                            ui.add_space(5.0);
                        }
                    });

                ui.add_space(10.0);
                ui.separator();
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui
                        .hyperlink_to(
                            RichText::new("GitHub repository (KiaroSama/Numera-Wiz)")
                                .size(t.font_size - 0.5)
                                .color(t.focus),
                            REPO_URL,
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        ctx.open_url(egui::OpenUrl::new_tab(REPO_URL));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if theme::primary_button(ui, t, true, "Close").clicked() {
                            close_now = true;
                        }
                    });
                });
            });
        self.donate_open = open && !close_now;
    }
}
