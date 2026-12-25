// SPDX-License-Identifier: GPL-3.0-or-later

pub const APP_IDENTIFIER: &str = "app.chesslab.desktop";

pub fn run() {
    tauri::Builder::default()
        .run(tauri::generate_context!())
        .expect("error while running CHESSLAB");
}

#[cfg(test)]
mod tests {
    use super::APP_IDENTIFIER;

    #[test]
    fn bundle_identifier_is_fixed() {
        assert_eq!(APP_IDENTIFIER, "app.chesslab.desktop");
    }
}
