//! Zero-dependency English (default) & Russian localization for DualSense Bridge UI.

#![allow(dead_code)]

use crate::bridge::{BtHealthGrade, BtIssueCode, TriggerPreset};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    En,
    Ru,
}

impl Lang {
    pub fn from_code(code: &str) -> Self {
        if code.eq_ignore_ascii_case("ru") {
            Self::Ru
        } else {
            Self::En
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::Ru => "ru",
        }
    }
}

pub struct Strings {
    // Tabs
    pub tab_main: &'static str,
    pub tab_settings: &'static str,
    pub tab_test: &'static str,

    // Footer & Quick Actions
    pub btn_quit: &'static str,
    pub btn_check_updates: &'static str,
    pub btn_checking_updates: &'static str,
    pub btn_config_audio: &'static str,
    pub btn_reconnect: &'static str,
    pub btn_minimize_tray: &'static str,

    // Main Tab — Cards & Headers
    pub card_connection: &'static str,
    pub card_drivers: &'static str,
    pub card_metrics: &'static str,
    pub card_bt_checker: &'static str,

    // Main Tab — Statuses & Buttons
    pub status_waiting_pad: &'static str,
    pub status_connected: &'static str,
    pub status_charging: &'static str,
    pub status_wired_usb_detected: &'static str,
    pub jack_headphones: &'static str,
    pub jack_speaker: &'static str,
    pub vusb_attached: &'static str,
    pub vusb_waiting: &'static str,
    pub stream_active: &'static str,
    pub stream_idle: &'static str,
    pub haptics_on: &'static str,
    pub haptics_idle: &'static str,
    pub hidhide_cloaked_ok: &'static str,
    pub hidhide_not_installed: &'static str,
    pub hidhide_not_cloaked: &'static str,
    pub hidhide_waiting: &'static str,
    pub btn_cloak_bt: &'static str,
    pub btn_uncloak: &'static str,
    pub btn_install_drivers: &'static str,
    pub btn_installing: &'static str,
    pub btn_drivers_ok: &'static str,
    pub btn_power_off: &'static str,
    pub btn_recheck_bt: &'static str,
    pub btn_optimize_weak_bt: &'static str,
    pub btn_restore_low_lat: &'static str,
    pub tip_steam_input: &'static str,
    pub opus_loaded: &'static str,
    pub opus_missing: &'static str,

    // Settings Tab — 4 Grouped Cards
    pub grp_system: &'static str,
    pub grp_triggers_led: &'static str,
    pub grp_audio_haptics: &'static str,
    pub grp_latency_bt: &'static str,

    // Settings Controls
    pub lbl_language: &'static str,
    pub chk_bridge_enabled: &'static str,
    pub chk_auto_attach: &'static str,
    pub chk_synthetic_mac: &'static str,
    pub chk_hidhide_auto: &'static str,
    pub chk_keepalive: &'static str,
    pub chk_start_windows: &'static str,
    pub chk_min_tray: &'static str,
    pub chk_auto_updates: &'static str,

    pub lbl_idle_off: &'static str,
    pub lbl_trigger_cap: &'static str,
    pub lbl_lightbar: &'static str,
    pub lbl_idle_lightbar: &'static str,
    pub lbl_led_bright: &'static str,

    pub chk_speaker: &'static str,
    pub chk_mute_silent: &'static str,
    pub chk_mic_duplex: &'static str,
    pub chk_double_0x39: &'static str,
    pub chk_footstep_boost: &'static str,
    pub lbl_haptics_gain: &'static str,
    pub tip_quadraphonic: &'static str,

    pub chk_weak_bt_mode: &'static str,
    pub lbl_bt_buffer: &'static str,
    pub lbl_max_lat: &'static str,
    pub btn_reset_defaults: &'static str,
    pub btn_low_lat_preset: &'static str,

    // Test Tab
    pub grp_test_triggers: &'static str,
    pub grp_test_sound: &'static str,
    pub btn_apply_triggers: &'static str,
    pub btn_release_triggers: &'static str,
    pub btn_test_chime: &'static str,
    pub btn_test_haptics: &'static str,
    pub btn_test_footsteps: &'static str,
    pub btn_test_rumble: &'static str,
    pub btn_test_lightbar: &'static str,
    pub tip_test_opus: &'static str,
    pub canvas_idle_hint: &'static str,

    // Tray Menu & Balloon
    pub tray_open: &'static str,
    pub tray_check_updates: &'static str,
    pub tray_config_audio: &'static str,
    pub tray_reattach: &'static str,
    pub tray_power_off: &'static str,
    pub tray_quit: &'static str,
    pub tray_balloon_title: &'static str,
    pub tray_balloon_body: &'static str,

    // Combo Lists
    pub idle_opts: [&'static str; 5],
    pub trig_cap_opts: [&'static str; 5],
    pub lightbar_opts: [&'static str; 5],
    pub idle_lightbar_opts: [&'static str; 5],
    pub led_bright_opts: [&'static str; 3],
    pub bt_buf_opts: [&'static str; 5],
    pub max_lat_opts: [&'static str; 5],

    // Dialog titles & update progress
    pub dlg_update_title: &'static str,
    pub dlg_drivers_title: &'static str,
    pub dlg_audio_title: &'static str,
    pub dlg_up_to_date: &'static str,
    pub dlg_no_releases: &'static str,
    pub dlg_update_avail_fmt: &'static str,
    pub dlg_update_fail_prefix: &'static str,
    pub upd_downloading: &'static str,
    pub upd_installing: &'static str,
    pub usbip_missing: &'static str,
    pub tray_update_avail_title: &'static str,
    pub tray_update_avail_body: &'static str,
}

pub const STR_EN: Strings = Strings {
    tab_main: "Main",
    tab_settings: "Settings",
    tab_test: "Test",

    btn_quit: "Quit",
    btn_check_updates: "Check Updates",
    btn_checking_updates: "Checking...",
    btn_config_audio: "Setup 4ch Audio",
    btn_reconnect: "Reconnect USB",
    btn_minimize_tray: "Minimize to Tray",

    card_connection: "CONNECTION & CONTROLLER",
    card_drivers: "DRIVERS & RUNTIME",
    card_metrics: "LIVE LATENCY & LINK",
    card_bt_checker: "BLUETOOTH ADAPTER & LINK HEALTH",

    status_waiting_pad: "Waiting for Bluetooth DualSense...",
    status_connected: "Connected",
    status_charging: "Charging",
    status_wired_usb_detected: "Wired USB DualSense also connected",
    jack_headphones: "3.5mm Headphones",
    jack_speaker: "Built-in Speaker",
    vusb_attached: "Virtual USB/IP: Attached (Wired Mode)",
    vusb_waiting: "Virtual USB/IP: Waiting to attach",
    stream_active: "4ch Audio: ACTIVE",
    stream_idle: "4ch Audio: Idle",
    haptics_on: "HD Haptics: ON",
    haptics_idle: "HD Haptics: Idle",
    hidhide_cloaked_ok: "HidHide: Cloaked (OK — single virtual pad)",
    hidhide_not_installed: "HidHide: Not installed (optional)",
    hidhide_not_cloaked: "HidHide: NOT cloaked (click Cloak BT)",
    hidhide_waiting: "HidHide: Ready (waiting for BT pad)",
    btn_cloak_bt: "Cloak BT",
    btn_uncloak: "Uncloak",
    btn_install_drivers: "Install Drivers",
    btn_installing: "Installing...",
    btn_drivers_ok: "Drivers OK",
    btn_power_off: "Power Off Pad",
    btn_recheck_bt: "Re-Check BT",
    btn_optimize_weak_bt: "Optimize Weak BT",
    btn_restore_low_lat: "Restore Low-Latency",
    tip_steam_input: "Tip: Disable Steam Input for native DualSense games",
    opus_loaded: "Opus Audio (opus.dll): Loaded",
    opus_missing: "Opus Audio (opus.dll): Missing (Haptics OK)",

    grp_system: "BRIDGE & SYSTEM",
    grp_triggers_led: "TRIGGERS, POWER & LIGHTBAR",
    grp_audio_haptics: "AUDIO & HD HAPTICS",
    grp_latency_bt: "LATENCY & BLUETOOTH",

    lbl_language: "Language / Язык:",
    chk_bridge_enabled: "Enable Virtual USB Bridge",
    chk_auto_attach: "Auto-Attach Virtual USB (usbip-win2)",
    chk_synthetic_mac: "Synthetic USB MAC (Prevents BT Drop)",
    chk_hidhide_auto: "Auto-Cloak Raw BT via HidHide",
    chk_keepalive: "Keep-Alive (Prevent Controller Sleep)",
    chk_start_windows: "Start with Windows (Minimized)",
    chk_min_tray: "Minimize to System Tray on Close",
    chk_auto_updates: "Auto-Check GitHub Updates on Launch",

    lbl_idle_off: "Idle Auto Power-Off:",
    lbl_trigger_cap: "Adaptive Trigger Force Cap:",
    lbl_lightbar: "Lightbar Mode:",
    lbl_idle_lightbar: "When Not In Game:",
    lbl_led_bright: "Brightness:",

    chk_speaker: "Controller Speaker & 3.5mm Audio (Opus)",
    chk_mute_silent: "Auto-Mute Speaker Amp When Silent",
    chk_mic_duplex: "Bluetooth Mic Duplex (0xD4 -> USB Mic)",
    chk_double_0x39: "Double-Frame 0x39 (47 Hz Smooth BT)",
    chk_footstep_boost: "Micro-Haptics & Texture Detail Boost",
    lbl_haptics_gain: "HD Haptics Gain",
    tip_quadraphonic: "Auto via Main -> Setup 4ch Audio (Quadraphonic, Enhancements OFF, Mixer 100%)",

    chk_weak_bt_mode: "Weak BT Mode (-74% airtime, Haptics + Triggers)",
    lbl_bt_buffer: "Bluetooth Audio Buffer:",
    lbl_max_lat: "Max Haptic Queue Latency:",
    btn_reset_defaults: "Reset Defaults",
    btn_low_lat_preset: "Ultra-Low Latency",

    grp_test_triggers: "ADAPTIVE TRIGGERS TEST",
    grp_test_sound: "SOUND & HD HAPTICS TEST",
    btn_apply_triggers: "Apply Triggers",
    btn_release_triggers: "Release",
    btn_test_chime: "Speaker Chime",
    btn_test_haptics: "HD Haptics L/R",
    btn_test_footsteps: "Tactile Footsteps",
    btn_test_rumble: "Classic Rumble",
    btn_test_lightbar: "Test Lightbar",
    tip_test_opus: "Speaker Chime streams real 48 kHz CELT Opus via opus.dll; Haptics tests 3 kHz VCM directly.",
    canvas_idle_hint: "Connect a Bluetooth DualSense to see live button presses, sticks & touchpad.",

    tray_open: "Open DualSense Bridge",
    tray_check_updates: "Check for Updates...",
    tray_config_audio: "Configure 4ch Audio (Quad + 100%)",
    tray_reattach: "Reconnect Virtual USB",
    tray_power_off: "Power Off DualSense",
    tray_quit: "Quit DualSense Bridge",
    tray_balloon_title: "DualSense Bridge is running in tray",
    tray_balloon_body: "Click the tray icon anytime to open settings.",

    idle_opts: [
        "Never",
        "10 minutes",
        "15 minutes",
        "30 minutes",
        "60 minutes",
    ],
    trig_cap_opts: [
        "0 - 100% Native Force (Recommended)",
        "1 - 87.5% Force",
        "2 - 75% Force",
        "3 - 62.5% Force",
        "4 - 50% Force",
    ],
    lightbar_opts: [
        "Game Native (Recommended)",
        "Battery Gradient (Green -> Red)",
        "Static PlayStation Blue",
        "Static Amber",
        "Static White",
    ],
    idle_lightbar_opts: [
        "PlayStation Blue (One Color)",
        "Battery Charge (Green -> Red)",
        "Amber (One Color)",
        "Emerald Green (One Color)",
        "Clean White (One Color)",
    ],
    led_bright_opts: ["High", "Medium", "Low"],
    bt_buf_opts: [
        "32 (Ultra-Low Latency)",
        "36 (Low Latency)",
        "48 (Balanced - Default)",
        "64 (Weak BT Cushion)",
        "80 (Heavy Interference)",
    ],
    max_lat_opts: [
        "30 ms (Ultra-Low)",
        "48 ms (Low)",
        "60 ms (Balanced - Default)",
        "85 ms (Weak BT)",
        "120 ms (Max Cushion)",
    ],

    dlg_update_title: "DualSense Bridge Updates",
    dlg_drivers_title: "DualSense Bridge — Drivers",
    dlg_audio_title: "DualSense 4-Channel Audio Setup",
    dlg_up_to_date: "You are already running the latest version",
    dlg_no_releases: "No GitHub releases published yet.",
    dlg_update_avail_fmt: "Download and update silently now?\n(Shows progress at the bottom and restarts DualSense Bridge automatically.)",
    dlg_update_fail_prefix: "Could not check GitHub updates:",
    upd_downloading: "Updating to v",
    upd_installing: "Installing update & restarting...",
    usbip_missing: "MISSING",
    tray_update_avail_title: "DualSense Bridge update available",
    tray_update_avail_body: "Open DualSense Bridge and click Check Updates to install.",
};

pub const STR_RU: Strings = Strings {
    tab_main: "Основная",
    tab_settings: "Настройки",
    tab_test: "Тест",

    btn_quit: "Выход",
    btn_check_updates: "Проверить обнову",
    btn_checking_updates: "Проверка...",
    btn_config_audio: "4-кан. звук",
    btn_reconnect: "Переподкл. USB",
    btn_minimize_tray: "Свернуть в трей",

    card_connection: "ПОДКЛЮЧЕНИЕ И ГЕЙМПАД",
    card_drivers: "ДРАЙВЕРЫ И КОМПОНЕНТЫ",
    card_metrics: "ЗАДЕРЖКА И КАНАЛ",
    card_bt_checker: "ПРОВЕРКА BLUETOOTH-МОДУЛЯ",

    status_waiting_pad: "Ожидание Bluetooth DualSense...",
    status_connected: "Подключён",
    status_charging: "Зарядка",
    status_wired_usb_detected: "Также подключён проводной USB DualSense",
    jack_headphones: "Наушники 3.5 мм",
    jack_speaker: "Динамик геймпада",
    vusb_attached: "Вирт. USB/IP: Подключён (проводной режим)",
    vusb_waiting: "Вирт. USB/IP: Ожидание подключения",
    stream_active: "4-кан. звук: АКТИВЕН",
    stream_idle: "4-кан. звук: Ожидание",
    haptics_on: "HD-вибрация: ВКЛ",
    haptics_idle: "HD-вибрация: Тихо",
    hidhide_cloaked_ok: "HidHide: Скрыт (ОК — 1 геймпад в играх)",
    hidhide_not_installed: "HidHide: Не установлен (опционально)",
    hidhide_not_cloaked: "HidHide: НЕ скрыт (нажмите Скрыть BT)",
    hidhide_waiting: "HidHide: Готов (ждём BT-геймпад)",
    btn_cloak_bt: "Скрыть BT",
    btn_uncloak: "Показать",
    btn_install_drivers: "Установить",
    btn_installing: "Установка...",
    btn_drivers_ok: "Драйверы ОК",
    btn_power_off: "Выкл. геймпад",
    btn_recheck_bt: "Проверить BT",
    btn_optimize_weak_bt: "Оптимиз. слабый BT",
    btn_restore_low_lat: "Режим мин. задержки",
    tip_steam_input: "Совет: отключите Steam Input в играх с нативным DualSense",
    opus_loaded: "Opus Audio (opus.dll): Загружен",
    opus_missing: "Opus Audio (opus.dll): Нет (вибрация ОК)",

    grp_system: "МОСТ И СИСТЕМА",
    grp_triggers_led: "КУРКИ, ПИТАНИЕ И ПОДСВЕТКА",
    grp_audio_haptics: "АУДИО И HD-ВИБРАЦИЯ",
    grp_latency_bt: "ЗАДЕРЖКА И BLUETOOTH",

    lbl_language: "Язык / Language:",
    chk_bridge_enabled: "Включить виртуальный USB-мост",
    chk_auto_attach: "Авто-подключение USB (usbip-win2)",
    chk_synthetic_mac: "Синтетический MAC (защита от обрыва BT)",
    chk_hidhide_auto: "Авто-скрытие BT через HidHide",
    chk_keepalive: "Keep-Alive (не давать геймпаду спать)",
    chk_start_windows: "Автозапуск с Windows (в трей)",
    chk_min_tray: "Сворачивать в трей при закрытии",
    chk_auto_updates: "Автопроверка обновлений с GitHub",

    lbl_idle_off: "Автовыключение при простое:",
    lbl_trigger_cap: "Ограничение силы курков:",
    lbl_lightbar: "Режим подсветки:",
    lbl_idle_lightbar: "Вне игры (простой):",
    lbl_led_bright: "Яркость:",

    chk_speaker: "Динамик и 3.5 мм аудио (Opus)",
    chk_mute_silent: "Глушить усилитель динамика в тишине",
    chk_mic_duplex: "Микрофон по Bluetooth (0xD4 -> USB)",
    chk_double_0x39: "Двойной кадр 0x39 (47 Гц плавный BT)",
    chk_footstep_boost: "Усиление микро-вибрации и текстур",
    lbl_haptics_gain: "Усиление HD-вибрации",
    tip_quadraphonic: "Настройте кнопкой «4-кан. звук» на главной (Quadraphonic, без эффектов, 100%)",

    chk_weak_bt_mode: "Режим слабого BT (-74% трафика, вибро)",
    lbl_bt_buffer: "Буфер Bluetooth-аудио:",
    lbl_max_lat: "Макс. задержка очереди вибро:",
    btn_reset_defaults: "Сбросить",
    btn_low_lat_preset: "Мин. задержка",

    grp_test_triggers: "ТЕСТ АДАПТИВНЫХ КУРКОВ",
    grp_test_sound: "ТЕСТ ЗВУКА И HD-ВИБРАЦИИ",
    btn_apply_triggers: "Применить",
    btn_release_triggers: "Сбросить",
    btn_test_chime: "Звук динамика",
    btn_test_haptics: "HD-вибрация Л/П",
    btn_test_footsteps: "Шаги / текстура",
    btn_test_rumble: "Обычный румбл",
    btn_test_lightbar: "Тест подсветки",
    tip_test_opus: "Звук динамика проверяет 48 кГц CELT Opus (opus.dll); вибрация проверяет 3 кГц катушки.",
    canvas_idle_hint: "Подключите DualSense по Bluetooth для живого теста кнопок, стиков и тачпада.",

    tray_open: "Открыть DualSense Bridge",
    tray_check_updates: "Проверить обновления...",
    tray_config_audio: "Настроить 4-кан. звук (Quad + 100%)",
    tray_reattach: "Переподключить вирт. USB",
    tray_power_off: "Выключить DualSense",
    tray_quit: "Выход из DualSense Bridge",
    tray_balloon_title: "DualSense Bridge свернут в трей",
    tray_balloon_body: "Нажмите на иконку в трее, чтобы открыть окно.",

    idle_opts: [
        "Никогда",
        "10 минут",
        "15 минут",
        "30 минут",
        "60 минут",
    ],
    trig_cap_opts: [
        "0 - 100% полная сила (реком.)",
        "1 - 87.5% силы",
        "2 - 75% силы",
        "3 - 62.5% силы",
        "4 - 50% силы",
    ],
    lightbar_opts: [
        "Как в игре (рекомендуется)",
        "По заряду батареи (зел. -> красн.)",
        "Статичный синий PlayStation",
        "Статичный янтарный",
        "Статичный белый",
    ],
    idle_lightbar_opts: [
        "Синий PS (один цвет)",
        "Заряд батареи (зел. -> красн.)",
        "Янтарный (один цвет)",
        "Изумрудный (один цвет)",
        "Белый (один цвет)",
    ],
    led_bright_opts: ["Высокая", "Средняя", "Низкая"],
    bt_buf_opts: [
        "32 (Ультра-мин. задержка)",
        "36 (Низкая)",
        "48 (Баланс — по умолч.)",
        "64 (Для слабого BT)",
        "80 (Сильные помехи)",
    ],
    max_lat_opts: [
        "30 мс (Ультра-мин.)",
        "48 мс (Низкая)",
        "60 мс (Баланс — по умолч.)",
        "85 мс (Слабый BT)",
        "120 мс (Макс. запас)",
    ],

    dlg_update_title: "Обновления DualSense Bridge",
    dlg_drivers_title: "DualSense Bridge — Драйверы",
    dlg_audio_title: "Настройка 4-кан. звука DualSense",
    dlg_up_to_date: "У вас уже установлена последняя версия",
    dlg_no_releases: "На GitHub пока нет опубликованных релизов.",
    dlg_update_avail_fmt: "Скачать и обновить тихо сейчас?\n(Прогресс отобразится снизу, приложение перезапустится автоматически.)",
    dlg_update_fail_prefix: "Не удалось проверить обновления на GitHub:",
    upd_downloading: "Обновление до v",
    upd_installing: "Установка и перезапуск...",
    usbip_missing: "НЕТ",
    tray_update_avail_title: "Доступно обновление DualSense Bridge",
    tray_update_avail_body: "Откройте приложение и нажмите «Проверить обнову».",
};

pub fn strings(lang: Lang) -> &'static Strings {
    match lang {
        Lang::En => &STR_EN,
        Lang::Ru => &STR_RU,
    }
}

pub fn trigger_preset_label(lang: Lang, preset: TriggerPreset) -> &'static str {
    match lang {
        Lang::En => preset.label(),
        Lang::Ru => match preset {
            TriggerPreset::Off => "Выкл (отпустить)",
            TriggerPreset::SoftResistance => "Мягкое сопротивление",
            TriggerPreset::HardWall => "Жёсткая стена",
            TriggerPreset::WeaponBreak => "Срыв курка (оружие)",
            TriggerPreset::BowSnap => "Натяжение лука",
            TriggerPreset::MachineGun => "Пулемёт (вибрация)",
            TriggerPreset::SlopeRamp => "Плавное нарастание",
            TriggerPreset::Galloping => "Пульсация (галоп)",
        },
    }
}

pub fn bt_grade_badge(lang: Lang, grade: BtHealthGrade) -> &'static str {
    match (lang, grade) {
        (Lang::En, BtHealthGrade::Optimal) => "OPTIMAL",
        (Lang::En, BtHealthGrade::Good) => "GOOD",
        (Lang::En, BtHealthGrade::Moderate) => "MODERATE",
        (Lang::En, BtHealthGrade::Weak) => "WEAK BT WARNING",
        (Lang::En, BtHealthGrade::Unknown) => "NO BT ADAPTER",
        (Lang::Ru, BtHealthGrade::Optimal) => "ОТЛИЧНО",
        (Lang::Ru, BtHealthGrade::Good) => "ХОРОШО",
        (Lang::Ru, BtHealthGrade::Moderate) => "СРЕДНЕ / ПОМЕХИ",
        (Lang::Ru, BtHealthGrade::Weak) => "СЛАБЫЙ BLUETOOTH!",
        (Lang::Ru, BtHealthGrade::Unknown) => "НЕТ BT-АДАПТЕРА",
    }
}

pub fn bt_diagnosis_tip(lang: Lang, issue: BtIssueCode, weak_mode: bool) -> &'static str {
    match (lang, issue) {
        (Lang::En, BtIssueCode::None) => {
            if weak_mode {
                "Bluetooth link is healthy (Weak BT optimization mode is active)."
            } else {
                "Bluetooth adapter & link are fast and stable. Full HD Haptics, Adaptive Triggers & Speaker ready."
            }
        }
        (Lang::En, BtIssueCode::OptimizedActive) => {
            "Weak BT optimization mode is active (-74% BT airtime, HD Haptics + Adaptive Triggers kept smooth)."
        }
        (Lang::En, BtIssueCode::NoAdapterFound) => {
            "No active Windows Bluetooth radio detected. Enable Bluetooth or plug in a BT 5.0+ adapter."
        }
        (Lang::En, BtIssueCode::CounterfeitCsr) => {
            "Weak / counterfeit CSR8510 BT dongle detected! High stutter risk under audio+haptics. Click 'Optimize Weak BT' (-74% bandwidth) or upgrade to BT 5.3+."
        }
        (Lang::En, BtIssueCode::LegacyBt4) => {
            "Legacy Bluetooth 4.x module detected (limited EDR headroom). Click 'Optimize Weak BT' to keep triggers & HD haptics smooth without lag."
        }
        (Lang::En, BtIssueCode::MissingEdr) => {
            "Bluetooth adapter lacks 3/5-slot EDR support for 547B audio packets. Click 'Optimize Weak BT' (Haptics-Only 142B + buffer 64)."
        }
        (Lang::En, BtIssueCode::CoConnectedAudio) => {
            "Another Bluetooth audio device (headphones/speaker) is sharing this BT radio! Disconnect BT audio or click 'Optimize Weak BT' to avoid haptics lag."
        }
        (Lang::En, BtIssueCode::HighWriteLatency) => {
            "High Bluetooth TX latency / spikes detected (2.4 GHz noise, missing PC Wi-Fi antenna, or weak dongle). Click 'Optimize Weak BT' to cut BT traffic by 74%."
        }
        (Lang::En, BtIssueCode::LowPollRate) => {
            "Low controller poll rate (<200 Hz vs 250 Hz nominal). Move USB BT dongle to a front USB 2.0 port / check antenna, or click 'Optimize Weak BT'."
        }
        (Lang::En, BtIssueCode::Usb3DongleNoise) => {
            "Budget USB BT nano dongle detected on a USB 3.0 port (2.4 GHz interference risk). Prefer a black USB 2.0 port + short extension, or click 'Optimize Weak BT'."
        }
        (Lang::En, BtIssueCode::BudgetNanoDongle) => {
            "Budget USB BT nano dongle detected. If you notice trigger lag or crackles, use a USB 2.0 extension cable or click 'Optimize Weak BT'."
        }
        (Lang::Ru, BtIssueCode::None) => {
            if weak_mode {
                "Канал Bluetooth стабилен (активен режим оптимизации слабого BT)."
            } else {
                "Bluetooth-модуль и канал быстрые и стабильные. HD-вибрация, курки и динамик работают на минимуме задержки."
            }
        }
        (Lang::Ru, BtIssueCode::OptimizedActive) => {
            "Активен режим оптимизации слабого BT (-74% трафика, HD-вибрация и адаптивные курки работают плавно)."
        }
        (Lang::Ru, BtIssueCode::NoAdapterFound) => {
            "Активный Bluetooth-адаптер Windows не найден. Включите Bluetooth или подключите адаптер BT 5.0+."
        }
        (Lang::Ru, BtIssueCode::CounterfeitCsr) => {
            "Обнаружен слабый / поддельный CSR8510 свисток! Высокий риск лагов. Нажмите «Оптимиз. слабый BT» (-74% трафика) или замените адаптер на BT 5.3+."
        }
        (Lang::Ru, BtIssueCode::LegacyBt4) => {
            "Устаревший модуль Bluetooth 4.x (малый запас канала). Нажмите «Оптимиз. слабый BT», чтобы курки и HD-вибрация работали без лагов."
        }
        (Lang::Ru, BtIssueCode::MissingEdr) => {
            "BT-адаптер не поддерживает 3/5-слотовый EDR для пакетов 547Б. Нажмите «Оптимиз. слабый BT» (только вибро 142Б + буфер 64)."
        }
        (Lang::Ru, BtIssueCode::CoConnectedAudio) => {
            "К этому же BT-модулю подключены Bluetooth-наушники/колонка! Отключите BT-аудио или нажмите «Оптимиз. слабый BT», чтобы убрать лаги."
        }
        (Lang::Ru, BtIssueCode::HighWriteLatency) => {
            "Высокая задержка отправки по BT (помехи 2.4 ГГц, не прикручена антенна материнки или слабый модуль). Нажмите «Оптимиз. слабый BT» (-74% трафика)."
        }
        (Lang::Ru, BtIssueCode::LowPollRate) => {
            "Пониженная частота опроса (<200 Гц вместо 250 Гц). Переставьте BT-свисток в USB 2.0 / проверьте антенну ПК или нажмите «Оптимиз. слабый BT»."
        }
        (Lang::Ru, BtIssueCode::Usb3DongleNoise) => {
            "Бюджетный USB BT-свисток в порту USB 3.0 (помехи 2.4 ГГц!). Переткните в чёрный USB 2.0 + удлинитель или нажмите «Оптимиз. слабый BT»."
        }
        (Lang::Ru, BtIssueCode::BudgetNanoDongle) => {
            "Обнаружен бюджетный USB BT-свисток. При треске звука или лаге курков используйте удлинитель USB 2.0 или нажмите «Оптимиз. слабый BT»."
        }
    }
}
