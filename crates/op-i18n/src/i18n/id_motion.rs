//! Motion, audio and cursor-swarm UI strings (overflow shard of the collaboration table).

pub fn lookup(key: &str) -> Option<&'static str> {
    Some(match key {
        "motion.preset.fadeIn" => "Muncul perlahan",
        "motion.preset.slideUp" => "Geser ke atas",
        "motion.preset.slideDown" => "Geser ke bawah",
        "motion.preset.slideLeft" => "Geser ke kiri",
        "motion.preset.slideRight" => "Geser ke kanan",
        "motion.preset.scaleIn" => "Membesar masuk",
        "motion.preset.pop" => "Meletup",
        "motion.preset.rotateIn" => "Berputar masuk",
        "motion.preset.pulse" => "Denyut",
        "motion.preset.spin" => "Putar",
        "motion.preset.custom" => "Khusus",
        "motion.transition.title" => "Transisi",
        "motion.transition.add" => "+ Tambah transisi",
        "motion.timeline.toggle" => "Linimasa",
        "motion.timeline.play" => "Putar",
        "motion.timeline.pause" => "Jeda",
        "motion.timeline.loop" => "Ulang",
        "motion.timeline.empty" => "Tidak ada gerak di layar ini",
        "motion.timeline.staticHint" => "Mengedit tata letak statis",
        "audio.import" => "Impor audio",
        "audio.generate" => "Sulih suara sistem",
        "audio.neural" => "Suara alami (online)",
        "audio.busy" => "Menyiapkan audio…",
        "audio.title" => "Sulih suara",
        "audio.selectText" => {
            "Pilih lapisan teks yang akan dinarasikan, lalu pilih Sulih suara otomatis."
        }
        "motion.timeline.pickId" => "Pilih ID gerak",
        "motion.keyframe.title" => "Keyframe {{index}} dari {{count}}",
        "motion.keyframe.addProperty" => "+ Tambah properti",
        "settings.system.agentSwarm" => "Kawanan kursor",
        "settings.system.agentSwarmDesc" => {
            "Kursor agen dan placeholder kerangka saat desain dibuat."
        }
        _ => return None,
    })
}
