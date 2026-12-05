//! Motion, audio and cursor-swarm UI strings (overflow shard of the collaboration table).

pub fn lookup(key: &str) -> Option<&'static str> {
    Some(match key {
        "motion.preset.fadeIn" => "Fondu entrant",
        "motion.preset.slideUp" => "Glisser vers le haut",
        "motion.preset.slideDown" => "Glisser vers le bas",
        "motion.preset.slideLeft" => "Glisser vers la gauche",
        "motion.preset.slideRight" => "Glisser vers la droite",
        "motion.preset.scaleIn" => "Zoom entrant",
        "motion.preset.pop" => "Apparition",
        "motion.preset.rotateIn" => "Rotation entrante",
        "motion.preset.pulse" => "Pulsation",
        "motion.preset.spin" => "Rotation",
        "motion.preset.custom" => "Personnalisé",
        "motion.transition.title" => "Transition",
        "motion.transition.add" => "+ Ajouter une transition",
        "motion.timeline.toggle" => "Chronologie",
        "motion.timeline.play" => "Lire",
        "motion.timeline.pause" => "Pause",
        "motion.timeline.loop" => "Boucle",
        "motion.timeline.empty" => "Aucune animation sur cet écran",
        "motion.timeline.staticHint" => "Modification de la mise en page statique",
        "audio.import" => "Importer de l'audio",
        "audio.generate" => "Voix off système",
        "audio.neural" => "Voix naturelle (en ligne)",
        "audio.busy" => "Préparation de l'audio…",
        "audio.title" => "Voix off",
        "audio.selectText" => {
            "Sélectionnez les calques de texte à narrer, puis choisissez Voix off automatique."
        }
        "motion.timeline.pickId" => "Choisir un ID d'animation",
        "motion.keyframe.title" => "Image clé {{index}} sur {{count}}",
        "motion.keyframe.addProperty" => "+ Ajouter une propriété",
        "settings.system.agentSwarm" => "Essaim de curseurs",
        "settings.system.agentSwarmDesc" => {
            "Curseurs d'agents et squelettes de chargement pendant la génération."
        }
        _ => return None,
    })
}
