//! Which packages must never be touched and which are known preinstalled
//! clutter on ZUI / ZUXOS. A pattern ending in `.` is a prefix, any other one
//! is an exact name; both ignore case. Protected always wins over bloat; only
//! the exact names in `UNLOCKED` are let out of a protected prefix.
//! A bloat prefix covers system packages only: the user's own apps share the
//! vendors (games above all), and only an exact name may mark those. The names
//! in `STORE_APPS` count only for system packages too.

const PROTECTED: &[&str] = &[
    "android",
    // Framework, providers, telephony, SystemUI.
    "com.android.",
    "com.qualcomm.",
    "com.qti.",
    "vendor.qti.",
    "org.codeaurora.",
    "com.google.android.gms",
    "com.google.android.gsf",
    "com.google.android.packageinstaller",
    "com.android.vending",
    "com.google.android.permissioncontroller",
    "com.google.android.webview",
    "com.zui.launcher",
    "com.zui.systemui",
    "com.zui.settings",
    "com.zui.keyguard",
    "com.zui.provider",
    "com.zui.ime",
    "com.zui.safecenter",
    "com.zui.deviceidentifier",
    "com.lenovo.security",
    "com.lenovo.simplerapp",
    "com.motorola.android.providers.settings",
    "com.lenovo.lsf.device",
    // Root managers: removing one loses root.
    "com.topjohnwu.magisk",
    "io.github.vvb2060.magisk",
    "me.weishu.kernelsu",
    "com.rifsxd.ksunext",
    "org.bakasu.bakasu",
    "cam.caesar.vn",
    "me.bmax.apatch",
    "com.linux.permissionmanager",
];

/// Bloat under a protected prefix. Exact names; everything else there stays
/// protected.
const UNLOCKED: &[(&str, &str)] = &[
    ("com.android.bips", "Built-in print service"),
    ("com.android.dreams.basic", "Basic screen saver"),
    ("com.android.egg", "Android easter egg"),
    ("com.android.managedprovisioning", "Work profile setup"),
    ("com.android.music", "AOSP Music"),
    ("com.android.printspooler", "Print spooler"),
    ("com.android.traceur", "System tracing"),
    ("com.android.wallpaper.livepicker", "Live wallpaper picker"),
    ("com.qti.qcc", "Qualcomm data collection (QCC)"),
    (
        "com.qualcomm.qti.devicestatisticsservice",
        "Qualcomm device statistics",
    ),
];

const BLOAT: &[(&str, &str)] = &[
    ("com.zui.browser", "ZUI Browser"),
    ("com.zui.game", "ZUI Game Center"),
    ("com.zui.gamespace", "ZUI Game Space"),
    ("com.zui.video", "ZUI Video"),
    ("com.zui.music", "ZUI Music"),
    ("com.zui.reader", "ZUI Reader"),
    ("com.zui.readingclub", "ZUI Reader"),
    ("com.zui.appmarket", "ZUI app store"),
    ("com.zui.market", "ZUI app store"),
    ("com.zui.usercenter", "ZUI account"),
    ("com.zui.feedback", "ZUI feedback"),
    ("com.zui.assistant", "ZUI assistant"),
    ("com.zui.zim", "ZUI Chat"),
    ("com.zui.weather", "ZUI Weather"),
    ("com.lenovo.leos.appstore", "Lenovo App Store"),
    ("com.lenovo.leos.cloud.sync", "Lenovo Cloud sync"),
    ("com.lenovo.lsf", "Lenovo account / push"),
    ("com.lenovo.browser", "Lenovo Browser"),
    ("com.lenovo.club.app", "Lenovo Club"),
    ("com.lenovo.payplugin", "Lenovo Pay"),
    // Preinstalled stubs and Chinese apps.
    ("com.baidu.", "Baidu"),
    ("com.tencent.", "Tencent (QQ/WeChat/game)"),
    ("com.taobao.", "Taobao"),
    ("com.tmall.", "Tmall"),
    ("com.alibaba.", "Alibaba"),
    ("com.jingdong.", "JD.com"),
    ("com.xunmeng.pinduoduo", "Pinduoduo"),
    ("com.sina.", "Weibo / Sina"),
    ("com.ss.android.", "ByteDance (Douyin/Toutiao)"),
    ("com.smile.gifmaker", "Kuaishou"),
    ("com.qiyi.", "iQiyi"),
    ("com.iqiyi.", "iQiyi"),
    ("com.youku.", "Youku"),
    ("com.sohu.", "Sohu"),
    ("com.netease.", "NetEase"),
    ("com.kugou.", "Kugou Music"),
    ("com.UCMobile", "UC Browser"),
    ("com.autonavi.", "Amap"),
    ("com.meituan.", "Meituan"),
    ("com.wuba.", "58.com"),
    ("com.zhihu.", "Zhihu"),
    ("ctrip.android.view", "Ctrip"),
    ("com.facebook.", "Facebook (preinstalled stub)"),
    ("com.netflix.", "Netflix (preinstalled)"),
    // Lenovo / ZUI / Legion apps preinstalled on TB323FU (ZUXOS), matched on a real device.
    ("com.lenovo.legionzone", "Legion Zone"),
    ("com.lenovo.minigamelauncher", "Mini games"),
    ("com.lenovo.hyperengine", "Lenovo HyperEngine (GameHub)"),
    ("com.lenovo.xbb", "Xiang Bang Bang"),
    ("com.lenovo.office", "Lenovo Office"),
    ("com.lenovo.nceetj.educenterhd", "Lenovo Education Center"),
    ("com.lenovo.hybridworkspace", "Lenovo Hybrid Workspace"),
    ("com.tblenovo.center", "Lenovo Vantage / Tab Center"),
    ("com.tblenovo.tabpushout", "Lenovo ad push"),
    ("com.migu.miguplay.lenovo", "Migu Play (cloud game)"),
    ("com.xiaoji.egggame.lenovo", "Xiaoji Cloud Game (Lenovo)"),
    ("com.phoenix.read", "Preinstalled novel reader"),
    ("com.newskyer.draw", "Preinstalled drawing app"),
    ("net.huanci.hsjpro", "Huashijie Pro (drawing, CN)"),
    ("cn.canva.editor", "Canva (preinstalled)"),
    ("com.zui.clone", "Lenovo/ZUI Clone (data transfer)"),
    // AI features of ZUXOS.
    (
        "com.lenovo.menu_assistant.hd",
        "Lenovo Xiaotian (AI assistant)",
    ),
    ("com.lenovo.xiaotian.trigger", "Xiaotian voice wake-up"),
    ("com.zui.ai.aiservice", "ZUI AI service"),
    ("com.zui.ai.assistant", "ZUI AI assistant"),
    ("com.zui.ai.lens", "ZUI AI Lens"),
    ("com.zui.ai.stylus", "ZUI AI stylus"),
    ("com.zui.writingtools", "ZUI AI writing tools"),
    ("com.lenovo.levoice.caption", "LeVoice AI captions"),
    ("com.lenovo.levoice_agent", "LeVoice agent"),
    ("com.zui.camera.assistant", "ZUI Camera assistant"),
    // Stylus, keyboard and multi-device extras.
    ("com.lenovo.penservice", "Lenovo Pen service"),
    ("com.zui.pengen", "ZUI PenGen"),
    ("com.zui.keyboardupdate.olympia", "Lenovo keyboard updater"),
    ("com.zui.desktoplauncher", "ZUI PC mode launcher"),
    ("com.zui.udevice", "ZUI device connection"),
    ("com.zui.wifip2p", "ZUI File transfer"),
    // Replaceable everyday apps.
    ("com.zui.deskclock", "ZUI Clock"),
    ("com.zui.calculator", "ZUI Calculator"),
    ("com.zui.contacts", "ZUI Contacts (app only)"),
    ("com.zui.calendar", "ZUI Calendar"),
    ("com.zui.calendar.overlay.", "ZUI Calendar theme"),
    ("com.zui.notes", "ZUI Notes"),
    ("com.lenovo.document", "Lenovo Document viewer"),
    ("com.lenovo.weathercenter", "Lenovo Weather center"),
    ("com.lenovo.screensaver", "ZUI Standby mode"),
    ("com.lenovo.lfh.tianjiao.tablet", "Lenovo Learning space"),
    ("com.tblenovo.ue.config", "Lenovo Vantage resources"),
    // System updates. The engine downloads and installs them, the other two are
    // its screens. The System Update page restores all three.
    ("com.lenovo.ota", "Lenovo system update (OTA)"),
    ("com.lenovo.tbengine", "Lenovo update engine (OTA)"),
    ("com.tblenovo.lenovowhatsnew", "Lenovo What's New"),
    // Telemetry, logging, factory test and auto-install.
    ("com.zui.net.data.monitor", "ZUI data usage monitor"),
    ("com.lenovo.ue.device", "Lenovo user experience data"),
    ("com.zui.xlog", "ZUI Xlog (logging)"),
    ("com.zui.SecretCode", "Lenovo logger panel"),
    ("com.yha.factory", "Factory test kit"),
    ("com.lmsa.app.lmsapad", "Lenovo Rescue helper"),
    (
        "android.autoinstalls.config.Lenovo.tablet",
        "Lenovo app auto-install",
    ),
    ("com.wapi.wapicertmanage", "WAPI certificates (CN)"),
    (
        "com.google.android.printservice.recommendation",
        "Print service recommendation",
    ),
    // More preinstalled Chinese apps.
    ("com.dragon.read", "Fanqie free novels"),
    ("com.ximalaya.", "Himalaya (audio)"),
    ("com.duokan.", "Duokan Reader"),
    ("com.qihoo.", "Qihoo 360"),
    ("com.qihoo360.", "Qihoo 360"),
    ("com.dianping.", "Dianping"),
    ("com.suning.", "Suning"),
    ("com.achievo.vipshop", "Vipshop"),
    ("com.MobileTicket", "12306 (China rail tickets)"),
    ("com.cootek.", "TouchPal / Cootek"),
    ("com.estrongs.", "ES File Explorer"),
    ("com.ksmobile.", "Cheetah Mobile"),
    ("com.cmcm.", "Cheetah Mobile"),
    ("com.cleanmaster.", "Clean Master"),
    ("com.meitu.", "Meitu"),
    ("com.immomo.momo", "Momo"),
    ("com.duowan.", "YY"),
    ("com.p1.mobile.putong", "Tantan"),
    ("com.qunar.", "Qunar (travel)"),
    ("com.dangdang.", "Dangdang"),
    ("com.kaola.", "Kaola"),
    ("com.hupu.", "Hupu"),
    ("com.changba.", "Changba (karaoke)"),
    ("com.kuaishou.", "Kuaishou"),
    ("com.snda.", "Shanda"),
    // Preinstalled, often not as system packages, under the prefixes above.
    ("com.qihoo.aiwork", "Qihoo 360"),
    ("com.qiyi.video.pad", "iQiyi"),
    ("com.sohu.inputmethod.sogou.oem", "Sohu"),
    ("com.ss.android.ugc.aweme", "ByteDance (Douyin/Toutiao)"),
    ("com.youku.phone", "Youku"),
    // Common global stubs.
    ("com.amazon.appmanager", "Amazon (stub)"),
    // Common game stubs.
    ("com.king.", "King games (Candy Crush...)"),
    ("com.supercell.", "Supercell game"),
    ("com.gameloft.", "Gameloft game"),
    ("com.miniclip.", "Miniclip game"),
    ("com.outfit7.", "Talking Tom (game)"),
];

/// Apps people also install from a store, anywhere in the world. One the user
/// installed could not be restored after a removal, so like a prefix rule these
/// mark system packages only. Exact names.
const STORE_APPS: &[(&str, &str)] = &[
    ("com.lenovo.anyshare", "SHAREit"),
    ("com.zhiliaoapp.musically", "TikTok"),
    ("com.booking", "Booking.com"),
    ("cn.wps.moffice_eng", "WPS Office (preinstalled)"),
    ("com.orion.notein", "touchnotes (notes)"),
    ("com.mt.mtxx.mtxx", "Meitu (BeautyCam)"),
    (
        "com.amazon.mShop.android.shopping",
        "Amazon Shopping (stub)",
    ),
    ("com.linkedin.android", "LinkedIn (stub)"),
    ("com.spotify.music", "Spotify (preinstalled)"),
    ("com.instagram.android", "Instagram (stub)"),
    ("com.snapchat.android", "Snapchat (stub)"),
    ("com.twitter.android", "X / Twitter (stub)"),
    ("com.einnovation.temu", "Temu"),
    ("com.zzkko", "SHEIN"),
    ("com.contextlogic.wish", "Wish"),
    ("com.agoda.mobile.consumer", "Agoda (stub)"),
    ("com.google.android.apps.tachyon", "Google Meet"),
    ("com.google.android.apps.youtube.music", "YouTube Music"),
    ("com.google.android.videos", "Google TV / Play Movies"),
    ("com.google.android.apps.magazines", "Google News"),
    ("com.google.android.apps.books", "Play Books"),
    (
        "com.google.android.marvin.talkback",
        "TalkBack (screen reader)",
    ),
    (
        "com.google.android.accessibility.switchaccess",
        "Switch Access",
    ),
    ("com.xiaoji.egggame", "Xiaoji Cloud Game"),
    ("com.motorola.mobiledesktop", "Smart Connect (Motorola)"),
    ("com.motorola.mobiledesktop.core", "Smart Connect core"),
    ("com.eg.android.AlipayGphone", "Alipay"),
    ("com.sina.weibo", "Weibo / Sina"),
    ("com.netease.cloudmusic", "NetEase"),
];

fn matches(pattern: &str, pkg: &str) -> bool {
    if pattern.ends_with('.') {
        pkg.get(..pattern.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(pattern))
    } else {
        pkg.eq_ignore_ascii_case(pattern)
    }
}

pub fn is_protected(pkg: &str) -> bool {
    !UNLOCKED.iter().any(|(name, _)| matches(name, pkg))
        && PROTECTED.iter().any(|pattern| matches(pattern, pkg))
}

/// What a known preinstalled package is, or `None` if it is not one or is protected.
pub fn bloat_label(pkg: &str, system: bool) -> Option<&'static str> {
    if is_protected(pkg) {
        return None;
    }
    let store_apps = STORE_APPS.iter().chain(UNLOCKED).filter(|_| system);
    BLOAT
        .iter()
        .filter(|(pattern, _)| system || !pattern.ends_with('.'))
        .chain(store_apps)
        .find(|(pattern, _)| matches(pattern, pkg))
        .map(|&(_, label)| label)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_exact_name_is_a_valid_package_name() {
        let names = PROTECTED
            .iter()
            .copied()
            .chain(BLOAT.iter().chain(STORE_APPS).map(|&(name, _)| name));
        for name in names.filter(|name| !name.ends_with('.')) {
            assert!(crate::tools::is_package_name(name), "{name}");
        }
    }

    #[test]
    fn patterns_are_exact_unless_they_end_in_a_dot() {
        for bloat in [
            "com.tencent.mm",
            "com.zui.game",
            "com.lenovo.lsf",
            "COM.ZUI.GAME",
            "com.ucmobile",
        ] {
            assert!(bloat_label(bloat, true).is_some(), "{bloat}");
        }
        assert_eq!(bloat_label("com.zui.gamex", true), None);
        assert_eq!(bloat_label("com.tencent", true), None);
        assert!(is_protected("com.lenovo.lsf.device"));
        assert!(!is_protected("com.lenovo.lsf"));
    }

    #[test]
    fn a_prefix_rule_marks_system_packages_only() {
        for game in [
            "com.tencent.ig",
            "com.tencent.igce",
            "com.supercell.clashofclans",
        ] {
            assert_eq!(bloat_label(game, false), None, "{game}");
        }
        assert_eq!(bloat_label("com.baidu.map.location", true), Some("Baidu"));
        assert_eq!(bloat_label("com.baidu.map.location", false), None);
    }

    #[test]
    fn preinstalled_apps_known_by_name_are_bloat_system_or_not() {
        for (pkg, label) in [
            ("com.qihoo.aiwork", "Qihoo 360"),
            ("com.qiyi.video.pad", "iQiyi"),
            ("com.sohu.inputmethod.sogou.oem", "Sohu"),
            ("com.ss.android.ugc.aweme", "ByteDance (Douyin/Toutiao)"),
            ("com.youku.phone", "Youku"),
        ] {
            for system in [false, true] {
                assert_eq!(bloat_label(pkg, system), Some(label), "{pkg}");
            }
        }
    }

    #[test]
    fn apps_people_get_from_a_store_are_junk_only_as_system_packages() {
        for pkg in [
            "com.zhiliaoapp.musically",
            "cn.wps.moffice_eng",
            "com.spotify.music",
            "com.instagram.android",
            "com.booking",
            "com.lenovo.anyshare",
            "com.linkedin.android",
            "com.snapchat.android",
            "com.twitter.android",
            "com.google.android.apps.tachyon",
            "com.google.android.apps.youtube.music",
            "com.google.android.apps.books",
            "com.google.android.apps.magazines",
            "com.google.android.videos",
            "com.einnovation.temu",
            "com.zzkko",
            "com.contextlogic.wish",
            "com.agoda.mobile.consumer",
            "com.amazon.mShop.android.shopping",
            "com.orion.notein",
            "com.mt.mtxx.mtxx",
            "com.xiaoji.egggame",
            "com.motorola.mobiledesktop",
            "com.motorola.mobiledesktop.core",
            "com.eg.android.AlipayGphone",
            "com.sina.weibo",
            "com.netease.cloudmusic",
        ] {
            assert_eq!(bloat_label(pkg, false), None, "{pkg}");
            assert!(bloat_label(pkg, true).is_some(), "{pkg}");
        }
    }

    #[test]
    fn protected_packages_are_never_bloat() {
        for pkg in [
            "android",
            "com.android.systemui",
            "com.lenovo.lsf.device",
            "com.topjohnwu.magisk",
            "io.github.vvb2060.magisk",
            "me.weishu.kernelsu",
            "com.rifsxd.ksunext",
            "org.bakasu.bakasu",
            "cam.caesar.vn",
            "me.bmax.apatch",
            "com.linux.permissionmanager",
        ] {
            assert!(is_protected(pkg), "{pkg}");
            assert_eq!(bloat_label(pkg, true), None, "{pkg}");
            assert_eq!(bloat_label(pkg, false), None, "{pkg}");
        }
    }

    #[test]
    fn no_bloat_pattern_is_protected() {
        for (pattern, _) in BLOAT.iter().chain(STORE_APPS) {
            assert!(!is_protected(pattern), "{pattern}");
        }
    }

    #[test]
    fn what_the_slim_rom_drops_is_bloat_as_a_system_package() {
        for pkg in [
            "com.lenovo.menu_assistant.hd",
            "com.lenovo.xiaotian.trigger",
            "com.zui.ai.lens",
            "com.zui.ai.aiservice",
            "com.lenovo.penservice",
            "com.zui.deskclock",
            "com.zui.contacts",
            "com.zui.calendar",
            "com.zui.calendar.overlay.thin",
            "com.lenovo.ue.device",
            "com.yha.factory",
            "android.autoinstalls.config.Lenovo.tablet",
            "com.google.android.marvin.talkback",
            "com.lenovo.ota",
            "com.lenovo.tbengine",
            "com.tblenovo.lenovowhatsnew",
            "com.zui.net.data.monitor",
            "com.android.traceur",
            "com.android.dreams.basic",
            "com.android.wallpaper.livepicker",
            "com.android.managedprovisioning",
        ] {
            assert!(bloat_label(pkg, true).is_some(), "{pkg}");
        }
        // TalkBack is also a store app, so a user's own copy stays.
        assert_eq!(
            bloat_label("com.google.android.marvin.talkback", false),
            None
        );
        // What the slim ROM keeps.
        for pkg in [
            "com.zui.game.service",
            "com.zui.pp",
            "com.zui.engine",
            "com.zui.cores",
            "com.zui.camera",
            "com.zui.gallery",
        ] {
            assert_eq!(bloat_label(pkg, true), None, "{pkg}");
        }
    }

    #[test]
    fn only_the_unlocked_names_escape_a_protected_prefix() {
        for (pkg, _) in UNLOCKED {
            assert!(!is_protected(pkg), "{pkg}");
            assert!(bloat_label(pkg, true).is_some(), "{pkg}");
            assert_eq!(bloat_label(pkg, false), None, "{pkg}");
            // It must be there for a reason, and never a name protected exactly.
            assert!(!pkg.ends_with('.'), "{pkg}");
            assert!(
                PROTECTED
                    .iter()
                    .any(|p| p.ends_with('.') && matches(p, pkg)),
                "{pkg}"
            );
            assert!(!PROTECTED.contains(pkg), "{pkg}");
        }
        for pkg in [
            "com.android.providers.contacts",
            "com.android.printspooler.other",
            "com.qti.dpmserviceapp",
            "com.qualcomm.location",
        ] {
            assert!(is_protected(pkg), "{pkg}");
        }
    }
}
