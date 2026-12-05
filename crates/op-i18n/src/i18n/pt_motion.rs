//! Motion, audio and cursor-swarm UI strings (overflow shard of the collaboration table).

pub fn lookup(key: &str) -> Option<&'static str> {
    Some(match key {
        "motion.preset.fadeIn" => "Surgir",
        "motion.preset.slideUp" => "Deslizar para cima",
        "motion.preset.slideDown" => "Deslizar para baixo",
        "motion.preset.slideLeft" => "Deslizar para a esquerda",
        "motion.preset.slideRight" => "Deslizar para a direita",
        "motion.preset.scaleIn" => "Ampliar ao entrar",
        "motion.preset.pop" => "Saltar",
        "motion.preset.rotateIn" => "Girar ao entrar",
        "motion.preset.pulse" => "Pulsar",
        "motion.preset.spin" => "Girar",
        "motion.preset.custom" => "Personalizado",
        "motion.transition.title" => "Transição",
        "motion.transition.add" => "+ Adicionar transição",
        "motion.timeline.toggle" => "Linha do tempo",
        "motion.timeline.play" => "Reproduzir",
        "motion.timeline.pause" => "Pausar",
        "motion.timeline.loop" => "Repetir",
        "motion.timeline.empty" => "Nenhuma animação nesta tela",
        "motion.timeline.staticHint" => "Editando o layout estático",
        "audio.import" => "Importar áudio",
        "audio.generate" => "Narração do sistema",
        "audio.neural" => "Voz natural (online)",
        "audio.busy" => "Preparando áudio…",
        "audio.title" => "Narração",
        "audio.selectText" => {
            "Selecione as camadas de texto para narrar e escolha Narração automática."
        }
        "motion.timeline.pickId" => "Escolha um ID de animação",
        "motion.keyframe.title" => "Quadro-chave {{index}} de {{count}}",
        "motion.keyframe.addProperty" => "+ Adicionar propriedade",
        "settings.system.agentSwarm" => "Enxame de cursores",
        "settings.system.agentSwarmDesc" => {
            "Cursores de agentes e placeholders de esqueleto enquanto o design é gerado."
        }
        _ => return None,
    })
}
