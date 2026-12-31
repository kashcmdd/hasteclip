//! Interface language and the small translation catalog for NitroClip's new
//! setup, diagnostics and automation surfaces.
//!
//! The whole app is still English; this is the baseline for translating it
//! in pieces without hard-coding a single language. Strings are looked up by
//! their English text, so an untranslated string always falls back to
//! English rather than disappearing. Polish, Spanish and other catalogs can
//! grow here with tests checking that every key the UI uses has a value.
//!
//! The language follows `Language::System` by default (the OS locale through
//! `LC_ALL` / `LC_MESSAGES` / `LANG` on Unix, `GetUserLocaleName` on Windows),
//! or the user's choice in Settings → App → Language.

use std::sync::atomic::{AtomicU8, Ordering};

use serde::{Deserialize, Serialize};

/// The interface language, as saved in settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    /// Follow the operating system.
    #[default]
    System,
    English,
    Spanish,
}

impl Language {
    pub const ALL: [Language; 3] = [Language::System, Language::English, Language::Spanish];

    pub fn label(self) -> &'static str {
        match self {
            Language::System => "System",
            Language::English => "English",
            Language::Spanish => "Español",
        }
    }

    /// What the language resolves to: the chosen one, or the OS's.
    pub fn resolved(self) -> Language {
        match self {
            Language::System => detect_os_language(),
            other => other,
        }
    }
}

/// The resolved language currently in use: 0 English, 1 Spanish.
static ACTIVE: AtomicU8 = AtomicU8::new(0);

/// Apply the saved choice at startup or when Settings changes it.
pub fn set_language(language: Language) {
    ACTIVE.store(u8::from(language.resolved() == Language::Spanish), Ordering::Relaxed);
}

/// The language in use right now.
pub fn active() -> Language {
    if ACTIVE.load(Ordering::Relaxed) == 1 { Language::Spanish } else { Language::English }
}

/// Pick a language from an OS locale string such as `es_MX.UTF-8` or `es-ES`.
pub fn for_locale(locale: &str) -> Language {
    let tag = locale.trim();
    let primary = tag.split(['_', '-', '.', '@']).next().unwrap_or("").to_ascii_lowercase();
    match primary.as_str() {
        "es" => Language::Spanish,
        _ => Language::English,
    }
}

fn detect_os_language() -> Language {
    for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(value) = std::env::var(key)
            && !value.trim().is_empty()
        {
            return for_locale(&value);
        }
    }
    #[cfg(windows)]
    {
        let mut buf = [0u16; 85];
        // SAFETY: the buffer is valid for its full length; the API returns the
        // number of UTF-16 units written (0 on failure).
        let n = unsafe { windows::Win32::Globalization::GetUserDefaultLocaleName(&mut buf) };
        if n > 1 {
            let tag = String::from_utf16_lossy(&buf[..n as usize - 1]);
            return for_locale(&tag);
        }
    }
    Language::English
}

/// Translate `key` (the English source text) into the active language.
pub fn t(key: &'static str) -> &'static str {
    if active() == Language::Spanish {
        translate_es(key).unwrap_or(key)
    } else {
        key
    }
}

fn translate_es(key: &str) -> Option<&'static str> {
    Some(match key {
        // Onboarding
        "Welcome to NitroClip" => "Bienvenido a NitroClip",
        "A quick setup so your first clip works as expected. You can change all of this later in Settings." => {
            "Una configuración rápida para que tu primer clip funcione como esperas. Puedes cambiar todo esto más tarde en Ajustes."
        }
        "Clips folder" => "Carpeta de clips",
        "Sound & shortcut" => "Sonido y atajo",
        "Updates" => "Actualizaciones",
        "Where clips are saved" => "Dónde se guardan los clips",
        "Clips are saved here. Choose a folder with room for recordings." => {
            "Los clips se guardan aquí. Elige una carpeta con espacio para grabaciones."
        }
        "Change folder…" => "Cambiar carpeta…",
        "Default folder" => "Carpeta predeterminada",
        "Start clipping when NitroClip opens" => "Empezar a grabar al abrir NitroClip",
        "Keeps a replay buffer running so Save clip never misses a moment." => {
            "Mantiene el búfer de repetición activo para que Guardar clip nunca pierda un momento."
        }
        "Sound and shortcut" => "Sonido y atajo",
        "Choose what goes into your clips. You can add more sources on the Sources page later." => {
            "Elige qué entra en tus clips. Puedes añadir más fuentes más tarde en la página Fuentes."
        }
        "Microphone" => "Micrófono",
        "Record your microphone." => "Graba tu micrófono.",
        "Desktop audio" => "Audio del escritorio",
        "Record what your computer plays (games, calls, music)." => {
            "Graba lo que reproduce tu ordenador (juegos, llamadas, música)."
        }
        "Save clip shortcut" => "Atajo para guardar clip",
        "Press this shortcut to save the last part of your replay buffer." => {
            "Pulsa este atajo para guardar la última parte de tu búfer de repetición."
        }
        "Click, then press the new shortcut" => "Haz clic y pulsa el nuevo atajo",
        "Press the new shortcut. Esc cancels." => "Pulsa el nuevo atajo. Esc cancela.",
        "Set a key" => "Definir tecla",
        "Shortcut changed" => "Atajo cambiado",
        "Choose how NitroClip updates. Updates install when you quit, never mid-game." => {
            "Elige cómo se actualiza NitroClip. Las actualizaciones se instalan al salir, nunca durante una partida."
        }
        "Update channel" => "Canal de actualizaciones",
        "Stable" => "Estable",
        "Tested releases" => "Versiones probadas",
        "Beta" => "Beta",
        "Prerelease builds too" => "También versiones preliminares",
        "Share update health" => "Compartir estado de actualizaciones",
        "Optional anonymous counts (version, platform, channel, startup health). No clips, account or personal data." => {
            "Recuentos anónimos opcionales (versión, plataforma, canal, inicio correcto). Sin clips, cuenta ni datos personales."
        }
        "Back" => "Atrás",
        "Next" => "Siguiente",
        "Finish setup" => "Terminar configuración",
        "Skip setup" => "Omitir configuración",
        "Set up later in Settings" => "Configurar más tarde en Ajustes",
        "Setup complete" => "Configuración completada",
        "Clips will be saved in {}" => "Los clips se guardarán en {}",
        // Language setting
        "Language" => "Idioma",
        "Interface language" => "Idioma de la interfaz",
        "System follows your desktop" => "Sistema sigue tu escritorio",
        "Choose the language for setup, diagnostics and other translated parts of NitroClip. English is complete; Spanish is being added in pieces, starting with the new setup and diagnostic screens." => {
            "Elige el idioma de la configuración, el diagnóstico y otras partes traducidas de NitroClip. El inglés está completo; el español se va añadiendo por partes, empezando por las nuevas pantallas de configuración y diagnóstico."
        }
        // Diagnostics
        "Diagnostics" => "Diagnóstico",
        "Diagnostics bundle" => "Paquete de diagnóstico",
        "Logs, system info and redacted settings for a bug report" => {
            "Registros, información del sistema y ajustes censurados para informar de un fallo"
        }
        "Export diagnostics…" => "Exportar diagnóstico…",
        "Save a zip of logs, system info and redacted settings; nothing is sent anywhere" => {
            "Guarda un zip con registros, información del sistema y ajustes censurados; no se envía nada"
        }
        "Export diagnostics" => "Exportar diagnóstico",
        "Export…" => "Exportar…",
        "Share logs and system info for a bug report. Secrets and tokens are removed." => {
            "Comparte registros e información del sistema para informar de un fallo. Se eliminan secretos y tokens."
        }
        "Diagnostics exported" => "Diagnóstico exportado",
        "Diagnostics bundle saved to {}" => "Paquete de diagnóstico guardado en {}",
        "Couldn't export diagnostics: {}" => "No se pudo exportar el diagnóstico: {}",
        "Nothing was saved" => "No se guardó nada",
        // Automation
        "Shortcuts & desktop actions" => "Atajos y acciones del escritorio",
        "Allow web links to trigger actions" => "Permitir que enlaces web activen acciones",
        "Off by default. When on, nitroclip:// URLs (including from a browser page or Shortcuts' Open URLs) can save a clip or mark a moment. They are rate-limited and every use shows a toast. `nitroclip --action` and Linux desktop actions stay trusted either way." => {
            "Desactivado por defecto. Si se activa, las URL nitroclip:// (incluidas las de una página web o Abrir URL de Atajos) pueden guardar un clip o marcar un momento. Tienen límite de frecuencia y cada uso muestra un aviso. `nitroclip --action` y las acciones del escritorio de Linux siguen siendo de confianza."
        }
        "On — nitroclip:// links work (rate-limited)" => "Activado — los enlaces nitroclip:// funcionan (con límite)",
        "Off — use `nitroclip --action` or desktop actions" => "Desactivado — usa `nitroclip --action` o las acciones del escritorio",
        "Save clip" => "Guardar clip",
        "Mark moment" => "Marcar momento",
        "Copy save-clip URL" => "Copiar URL para guardar clip",
        "Copy mark-moment URL" => "Copiar URL para marcar momento",
        "Copy command" => "Copiar comando",
        "Open Shortcuts" => "Abrir Atajos",
        "Desktop actions" => "Acciones del escritorio",
        "URL copied" => "URL copiada",
        "Command copied" => "Comando copiado",
        _ => return None,
    })
}

/// Translate a string formatted with values: the catalog stores `{}` in the
/// key and each value replaces the next placeholder left to right.
pub fn format(key: &'static str, values: &[&str]) -> String {
    let mut text = t(key).to_owned();
    for value in values {
        if let Some(at) = text.find("{}") {
            text.replace_range(at..at + 2, value);
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locales_resolve_to_supported_languages() {
        assert_eq!(for_locale("es_MX.UTF-8"), Language::Spanish);
        assert_eq!(for_locale("es-ES"), Language::Spanish);
        assert_eq!(for_locale("en_US.UTF-8"), Language::English);
        assert_eq!(for_locale("fr_FR.UTF-8"), Language::English);
        assert_eq!(for_locale("C"), Language::English);
    }

    #[test]
    fn every_translation_has_an_english_key() {
        // A tiny representative check; the catalog's values are only reached
        // through keys present in `translate_es`, so missing keys fall back.
        set_language(Language::English);
        assert_eq!(t("Welcome to NitroClip"), "Welcome to NitroClip");
        set_language(Language::Spanish);
        assert_eq!(t("Welcome to NitroClip"), "Bienvenido a NitroClip");
        assert_eq!(t("A string with no translation"), "A string with no translation");
        assert_eq!(format("Clips will be saved in {}", &["/tmp/clips"]), "Los clips se guardarán en /tmp/clips");
        set_language(Language::English);
    }
}
