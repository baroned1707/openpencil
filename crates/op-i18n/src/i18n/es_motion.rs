//! Motion, audio and cursor-swarm UI strings (overflow shard of the collaboration table).

pub fn lookup(key: &str) -> Option<&'static str> {
    Some(match key {
        "motion.preset.fadeIn" => "Aparecer",
        "motion.preset.slideUp" => "Deslizar hacia arriba",
        "motion.preset.slideDown" => "Deslizar hacia abajo",
        "motion.preset.slideLeft" => "Deslizar a la izquierda",
        "motion.preset.slideRight" => "Deslizar a la derecha",
        "motion.preset.scaleIn" => "Escalar al entrar",
        "motion.preset.pop" => "Rebote",
        "motion.preset.rotateIn" => "Girar al entrar",
        "motion.preset.pulse" => "Pulso",
        "motion.preset.spin" => "Girar",
        "motion.preset.custom" => "Personalizado",
        "motion.transition.title" => "Transición",
        "motion.transition.add" => "+ Añadir transición",
        "motion.timeline.toggle" => "Línea de tiempo",
        "motion.timeline.play" => "Reproducir",
        "motion.timeline.pause" => "Pausa",
        "motion.timeline.loop" => "Bucle",
        "motion.timeline.empty" => "No hay animaciones en esta pantalla",
        "motion.timeline.staticHint" => "Editando el diseño estático",
        "audio.import" => "Importar audio",
        "audio.generate" => "Voz en off del sistema",
        "audio.neural" => "Voz natural (en línea)",
        "audio.busy" => "Preparando audio…",
        "audio.title" => "Voz en off",
        "audio.selectText" => {
            "Selecciona las capas de texto a narrar y luego elige Voz en off automática."
        }
        "motion.timeline.pickId" => "Elige un ID de animación",
        "motion.keyframe.title" => "Fotograma clave {{index}} de {{count}}",
        "motion.keyframe.addProperty" => "+ Añadir propiedad",
        "settings.system.agentSwarm" => "Enjambre de cursores",
        "settings.system.agentSwarmDesc" => {
            "Cursores de agentes y marcadores esqueleto mientras se genera un diseño."
        }
        _ => return None,
    })
}
