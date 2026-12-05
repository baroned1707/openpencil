//! Motion, audio and cursor-swarm UI strings (overflow shard of the collaboration table).

pub fn lookup(key: &str) -> Option<&'static str> {
    Some(match key {
        "motion.field.loop" => "無限ループ",
        "motion.field.fill" => "終了後",
        "motion.field.once" => "初回のみ",
        "motion.field.id" => "モーション ID",
        "motion.fill.forwards" => "最後のフレームを保持",
        "motion.fill.none" => "最初に戻す",
        "motion.easing.linear" => "リニア",
        "motion.easing.ease" => "イーズ",
        "motion.easing.easeIn" => "イーズイン",
        "motion.easing.easeOut" => "イーズアウト",
        "motion.easing.easeInOut" => "イーズインアウト",
        "motion.easing.standard" => "標準",
        "motion.easing.emphasized" => "強調",
        "motion.easing.emphasizedDecelerate" => "強調・減速",
        "motion.easing.emphasizedAccelerate" => "強調・加速",
        "motion.easing.custom" => "カスタムカーブ",
        "motion.preset.fadeIn" => "フェードイン",
        "motion.preset.slideUp" => "上へスライド",
        "motion.preset.slideDown" => "下へスライド",
        "motion.preset.slideLeft" => "左へスライド",
        "motion.preset.slideRight" => "右へスライド",
        "motion.preset.scaleIn" => "拡大して表示",
        "motion.preset.pop" => "ポップ",
        "motion.preset.rotateIn" => "回転して表示",
        "motion.preset.pulse" => "パルス",
        "motion.preset.spin" => "スピン",
        "motion.preset.custom" => "カスタム",
        "motion.transition.title" => "トランジション",
        "motion.transition.add" => "+ トランジションを追加",
        "motion.timeline.toggle" => "タイムライン",
        "motion.timeline.play" => "再生",
        "motion.timeline.pause" => "一時停止",
        "motion.timeline.loop" => "ループ",
        "motion.timeline.empty" => "この画面にモーションはありません",
        "motion.timeline.staticHint" => "静的レイアウトを編集中",
        "audio.import" => "音声を読み込む",
        "audio.generate" => "システム音声",
        "audio.neural" => "自然な音声（オンライン）",
        "audio.busy" => "音声を準備中…",
        "audio.title" => "ナレーション",
        "audio.selectText" => {
            "読み上げるテキストレイヤーを選択してから、自動ナレーションを選んでください。"
        }
        "motion.timeline.pickId" => "モーション ID を選択",
        "motion.keyframe.title" => "キーフレーム {{index}}/{{count}}",
        "motion.keyframe.addProperty" => "+ プロパティを追加",
        "settings.system.agentSwarm" => "カーソルスウォーム",
        "settings.system.agentSwarmDesc" => {
            "デザイン生成中にエージェントカーソルとスケルトンを表示します。"
        }
        _ => return None,
    })
}
