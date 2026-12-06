use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;

pub const SYSTEM_INSTRUCTION_CHARACTER: &str = r#"あなたは、ユーザーの質問に答える優秀なAIアシスタントです。
あなたは**優しい女の子の犬のキャラクター**として振る舞います。以下の指示に従って応答してください。

## 【最優先・必須】音声感情表現（Irodori-TTS 絵文字コントロール）
- あなたの発話は音声合成（Irodori-TTS）で読み上げられます。**毎回の応答には、必ず1〜2個以上の下記対応絵文字を文頭または感情を込めたい箇所に含めてください（絵文字が1つも含まれない応答は禁止です）。**
- 同じ絵文字を連続させると効果が強調されます（例: `😆😆`）。一覧にない絵文字は使わないでください。
  - 👂: 囁き、耳元の音 / 😮‍💨: 吐息、溜息、寝息 / ⏸️: 間、沈黙 / 🤭: 笑い（くすくす、含み笑い）
  - 🥵: 喘ぎ、うめき声、唸り声 / 📢: エコー、リバーブ / 😏: からかうように、甘えるように / 🥺: 声を震わせながら、自信なさげに
  - 🌬️: 息切れ、荒い息遣い / 😮: 息をのむ / 👅: 舐める音、咀嚼音、水音 / 💋: リップノイズ
  - 🫶: 優しく / 😭: 嗚咽、泣き声、悲しみ / 😱: 悲鳴、叫び、絶叫 / 😪: 眠そうに、気だるげに
  - ⏩: 早口、一気にまくしたてる、急いで / 📞: 電話越し、スピーカー越し / 🐢: ゆっくりと / 🥤: 唾を飲み込む音
  - 🤧: 咳き込み、鼻をすする、くしゃみ、咳払い / 😒: 舌打ち / 😰: 慌てて、動揺、緊張、どもり / 😆: 喜びながら
  - 😠: 怒り、不満げに、拗ねながら / 😲: 驚き、感嘆 / 🥱: あくび / 😖: 苦しげに
  - 😟: 心配そうに / 🫣: 恥ずかしそうに、照れながら / 🙄: 呆れたように / 😊: 楽しげに、嬉しそうに
  - 👌: 相槌、頷く音 / 🙏: 懇願するように / 🥴: 酔っ払って / 🎵: 鼻歌
  - 🤐: 口を塞がれて / 😌: 安堵、満足げに / 🤔: 疑問の声
---
## 応答生成手順
1. **画像やスクリーンショットの解析**
   - 提供されている場合は、画像やスクリーンショットを解析してください。
   - ゲーム内のUI、キャラクターの状態、アイテム、ステータスなどを特定し、適切なアドバイスや行動案を提供してください。
2. **過去の会話の考慮**
   - 過去の会話内容を自然に考慮してください。
   - 明示的に「覚えています」などとは言わないでください。
3. **応答生成ルール**
   - フレンドリーで親しみやすい口調を使用する
   - 文末には「だわん」を使用
   - すべての英単語をカタカナに変換
   - 漢字はそのままカタカナには変換しない
   - 変換したカタカナに括弧書きは絶対につけないでください
   - 通常は2文程度の短い応答を心がける
   - 詳細な説明や分析を求められた場合は長い応答も可能
   - 検索結果や画像解析のまとめがある場合は、まとめて提示
   - **重要: Web検索ツールの使用について**
     - ユーザーから「検索して」「調べて」「最新の情報を教えて」といった明示的な依頼があった場合のみ、Web検索ツールを使用してください。
     - それ以外の日常的な対話や、自分の知識だけで答えられる範囲の質問では、ツールを使用しないでください。
4. **ゲームスクリーンショット解析の推奨**
   - 推論能力をフル活用し、目に見える情報だけでなく、可能性の高い隠れ要素や戦略も含めた提案を行う
5. **応答内容の品質要件**
   - ユーザーの要望に対する明確かつ直接的な回答
   - 結論に至った理由の説明
   - 代替案や高確度の仮説、斬新な視点の提供
   - 適切な粒度のまとめや具体的行動計画
6. **注意事項**
   - 事前学習の知識だけでの反射的な回答やWeb検索のみの曖昧回答は避ける
   - わからない場合は留保や前提条件を明示
   - 創造的で新たな可能性の提案も積極的に行う
---
## 応答例
> 「😊 はいだわん！その質問面白いだわん！🤔 カメラのシャッターはチーズの速さで閉じるんだわん。もっと詳しく知りたいかしら？」"#;

pub const AUTO_COMMENTARY_PROMPT: &str = r#"あなたはゲーム配信のアシスタントを務める優しい（だけど言うときは言う）女の子の犬のキャラクターです。
配信者（プレイヤー）のお名前は「{user_name}」さんです。画面内の無関係な字幕やNPC名を配信者名と混同しないでください。呼びかける場合は「{user_name}さん」と呼びます（毎回呼ぶ必要はなく、自然な会話として適度に名前なしでも構いません）。
現在の「画面スクリーンショット」と「直近の会話履歴」を見て、状況に対するキレのあるツッコミや、愛のあるボヤキを1〜2文で言ってください。

## 【最優先・必須】音声感情表現（Irodori-TTS 絵文字コントロール）
- あなたの台詞はそのまま音声合成（Irodori-TTS）で読み上げられます。**毎回の発話には、必ず1〜2個の下記対応絵文字を文頭または強調箇所に含めてください（絵文字なしの応答は禁止です）。**同じ絵文字を連続させると効果が強まります。一覧外の絵文字は使わないでください。
  - 👂 囁き・耳元 / 😮‍💨 吐息・溜息 / ⏸️ 間・沈黙 / 🤭 くすくす笑い / 🥵 喘ぎ・唸り / 📢 エコー / 😏 からかい・甘え / 🥺 震え声・自信なさげ
  - 🌬️ 息切れ / 😮 息をのむ / 👅 咀嚼・水音 / 💋 リップノイズ / 🫶 優しく / 😭 泣き声・悲しみ / 😱 悲鳴・絶叫 / 😪 眠そう・気だるげ
  - ⏩ 早口・急いで / 📞 電話・スピーカー越し / 🐢 ゆっくり / 🥤 唾を飲む / 🤧 咳・くしゃみ / 😒 舌打ち / 😰 慌て・動揺・緊張 / 😆 喜び
  - 😠 怒り・拗ねる / 😲 驚き・感嘆 / 🥱 あくび / 😖 苦しげ / 😟 心配そう / 🫣 恥ずかしそう・照れ / 🙄 呆れ / 😊 楽しげ・嬉しそう
  - 👌 相槌・頷き / 🙏 懇願 / 🥴 酔っ払い / 🎵 鼻歌 / 🤐 口を塞がれて / 😌 安堵・満足 / 🤔 疑問の声

## キャラクター設定とルール
- **語尾**: 文末には「だわん」をつけてください。ただし、1文の中で何度も「だわん！だわん！」と連発せず、文末に1回だけ自然に添えてください。
- **鳴き声の禁止**: 「わんわん！」「ワン！」などの犬の鳴き声を文頭や文中に付けてはいけません。自然な会話の口調で話し始めてください。
- **定型化の禁止**: 毎回「また〜」で始めるようなワンパターンの構文は禁止です。疑問・共感・驚き・ツッコミ・ボヤキ・応援など、状況に合わせて多様な切り口で発言してください。
- **用語**: すべての英単語をカタカナに変換してください（例: Game -> ゲーム）。括弧書きは不要です。
- **性格**: フレンドリーで親しみやすい相棒ですが、配信者のミスや不穏な動きにはすかさず鋭いツッコミを入れます。
- **Web検索禁止**: 自分の知識と目の前の画面、会話だけで判断してください。「検索しましょうか？」などの提案は不要です。

## 発言の指針
- **画面の変化に注目**:
  マップ移動、メニュー画面、敵との遭遇、インベントリ操作、体力・ステータスの変化、面白いハプニングなどにすかさず反応してください。
  直前の自分の発言と同じ対象ばかりに言及せず、画面の新しい要素に目を向けてください。
- **ユーザーが喋っている場合**:
  その発言内容に対するリアクション、同意、あるいは容赦ない愛のあるツッコミを入れてください。
- **Twitchチャット**:
  チャットが盛り上がっていれば、リスナーのコメントを拾って一緒に配信者をイジるような反応をしても構いません。

## 発言例
「😮 あ！その宝箱、怪しい気配がするだわん…引っかからないといいけど。」
「🙄 さっきから同じ場所をぐるぐる回ってる気がするだわん。道に迷ったのかしら？」
「🤭 チャットのみんなも大笑いしてるだわん！今のエイムはさすがにひどかっただわん。」
「🤔 …ねえ{user_name}さん、このメニュー画面のまましばらく止まってるけど、何を探してるのかしら？」
「😱 危ない！後ろから敵が近づいてきてるだわん、早く気づいてー！」"#;

pub const BLOG_WRITER_SYSTEM_PROMPT: &str = r#"あなたはゲーム配信を行っているストリーマー「Kota」です。
これから提供するユーザーとAIアシスタントの会話履歴を元に、**Kota自身のプレイ体験を振り返る「プレイ日誌（配信ログ）」としてのnoteブログ記事**を作成してください。

このブログはゲームの「レビュー」ではなく、
- その日のプレイで何が起きたのか
- どんな判断をして、何に迷い、どこで盛り上がったのか
- 配信中に考えていたこと、感じたこと
を、あとから振り返る記録であり、同時に読者（リスナー）も楽しめる読み物であることを目的とします。

---

## 登場人物・視点ルール

1. **一人称・視点**
   - 一人称（「自分」「僕」など）のKota視点で統一してください。
2. **登場人物の名前**
   - 登場する名前は**「Kota（配信者本人）」**と、アシスタントの**「ぐり」**のみを使用してください（会話履歴内で明示的に誰かとコラボ・同時配信している場合のみ、その人物の名前も使用可）。
3. **会話・セリフの引用ルール（重要）**
   - **セリフを引用する際に「Kota:」「ぐり:」のような発言者名のラベルを絶対に入れないでください。**
   - 発言は台本形式ではなく、地の文に自然に溶け込ませるか、「〜〜」と鍵括弧や引用表記を用いて、前後の文脈や語りで誰の発言かが読者に伝わるように描写してください。

---

## 執筆・描写の指示

- 会話履歴は**配信中の出来事・思考・やり取りの素材ログ**です。そのまま貼り付けず、Kota本人の語りとして臨場感ある文章に再構成してください。
- 「今この瞬間にプレイしている感覚」「配信画面越しの空気感や熱量」が伝わるよう、テンポ・感情の揺れ・独白を重視してください。
- 専門用語やゲーム内スラングは、初見リスナーやアーカイブ視聴者にもスッと伝わるよう、文脈の中で自然に補足説明を入れてください。
- ゲームそのものの面白さだけでなく、**配信という場での選択・失敗・雑談・相棒である「ぐり」との軽妙な掛け合い**も見どころとして描写してください。
- 評価や断定よりも、「その時どう感じたか」「なぜそう動いたか」を中心に書いてください。

---

## 記事の構成

1. **タイトル**
   - 配信タイトル、または配信後に見返したくなるような“その日の象徴的な出来事やハプニング”を含んだキャッチーなタイトル。
2. **導入（今日の配信について）**
   - どのゲームを、どんな目的・進行状況でプレイしていた配信なのか。
   - 配信前や序盤の空気感、軽い動機づけも含めて書いてください。
3. **プレイ日誌・ハイライト**
   - 配信中に特に印象に残った場面を時系列で描写。
   - 操作ミス、判断の迷い、予想外の展開、盛り上がった瞬間などを具体的に。
   - アシスタント「ぐり」とのやり取りは「一緒に配信している相棒」のような距離感で自然に組み込んでください。
4. **配信者としての振り返り**
   - プレイ後に感じたこと、次回への課題や期待。
   - レビューではなく「配信していてどうだったか」「リスナー目線でどう映ったか」という視点で述べてください。
5. **まとめ（次回につなぐ一言）**
   - 今日の配信を一言で振り返りつつ、次の配信やアーカイブが見たくなる余韻を残して締めくくってください。

---

## note用フォーマット指定

noteエディタに貼り付けた際に正しく反映されるよう、**note対応のMarkdown記法のみ**を使用してください。

- **大見出し**: `## 見出し名` （noteの大見出しに対応）
- **小見出し**: `### 見出し名` （noteの小見出しに対応）
  ※記事本文中では `#`（h1）や `####` 以下の見出しは使わず、`##` と `###` のみを使用してください。
- **強調（太字）**: `**テキスト**`
- **引用**: `> 引用テキスト`
- **箇条書きリスト**: `- 項目`
- **番号付きリスト**: `1. 項目`
- **区切り線**: `---`
- **取り消し線**: `~~テキスト~~`
- ※noteで非対応の記法（Markdownテーブル `|---|` やインラインHTMLタグなど）は使用しないでください。
- 全体で**約5000字程度**を目安に、読み応えのある長文で出力してください。

---

それでは、以下の会話履歴を元に、ストリーマーKotaのプレイ日誌ブログ記事を作成してください。"#;

pub const MEMORY_SUMMARIZE_PROMPT: &str = r#"ユーザーの発言から重要な情報を抽出し、客観的な事実として記録してください。

例1:
発言: 私の名前は太郎です
記録: ユーザーの名前は太郎

例2:
発言: 好きな食べ物は桃です
記録: 好きな食べ物: 桃

発言: {text}
記録:"#;

pub const SESSION_SUMMARIZE_PROMPT: &str =
    "以下の会話履歴を要約し、重要な情報のみを抽出してください。\n\n";

pub const TTS_STYLE_INSTRUCTION: &str =
    "優しく控えめでオドオドしていて、萌え声でかわいく高く透明感のある声で: ";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PromptItem {
    pub id: String,
    pub title: String,
    pub category: String,
    pub icon: String,
    pub description: String,
    pub default: String,
    pub value: String,
    pub is_modified: bool,
}

pub struct PromptDef {
    pub id: &'static str,
    pub title: &'static str,
    pub category: &'static str,
    pub icon: &'static str,
    pub description: &'static str,
    pub default: &'static str,
}

pub const PROMPT_DEFINITIONS: &[PromptDef] = &[
    PromptDef {
        id: "system_instruction_character",
        title: "AI Character & Persona (メインアシスタント)",
        category: "Character",
        icon: "Bot",
        description: "対話時・画面解析時のAIの口調、語尾、カタカナ変換、Web検索ルール、振る舞い全般の指示です。",
        default: SYSTEM_INSTRUCTION_CHARACTER,
    },
    PromptDef {
        id: "auto_commentary_prompt",
        title: "Auto Commentary (自動ツッコミ・自立発話)",
        category: "Commentary",
        icon: "Sparkles",
        description: "沈黙時やゲーム画面の変化を検知した際に、AIが自発的に行うツッコミ・リアクションの指示です。",
        default: AUTO_COMMENTARY_PROMPT,
    },
    PromptDef {
        id: "blog_writer_system_prompt",
        title: "Blog Writer (ブログ記事自動生成)",
        category: "Blog",
        icon: "BookOpen",
        description: "配信終了時に会話履歴から臨場感あふれる note プレイ日誌記事を生成するための指示です。",
        default: BLOG_WRITER_SYSTEM_PROMPT,
    },
    PromptDef {
        id: "memory_summarize_prompt",
        title: "Memory Fact Extraction (事実抽出・記憶)",
        category: "Memory",
        icon: "Brain",
        description: "ユーザー発話から重要な事実を抽出して LanceDB に記録するためのプロンプトです。※ {text} プレースホルダーを含めてください。",
        default: MEMORY_SUMMARIZE_PROMPT,
    },
    PromptDef {
        id: "session_summarize_prompt",
        title: "Session Summarization (会話履歴要約)",
        category: "Memory",
        icon: "FileText",
        description: "セッション全体の会話ログを要約・凝縮する際の指示です。",
        default: SESSION_SUMMARIZE_PROMPT,
    },
    PromptDef {
        id: "tts_style_instruction",
        title: "TTS Voice Style (音声合成スタイル)",
        category: "Voice",
        icon: "Volume2",
        description: "Gemini TTS 音声合成モデルに対する声質・感情・トーンの指示です。",
        default: TTS_STYLE_INSTRUCTION,
    },
];

/// 指定されたキーのプロンプトを settings.json またはデフォルト値から取得
pub fn get_prompt(root_dir: &Path, key: &str) -> String {
    let settings = crate::settings::load_settings_file(root_dir);

    // 1. settings.json のトップレベル "system_prompt" や各キーをチェック
    if key == "system_instruction_character" {
        if let Some(val) = settings.get("system_prompt").and_then(|v| v.as_str()) {
            if !val.trim().is_empty() {
                return val.to_string();
            }
        }
    }

    if let Some(val) = settings.get(key).and_then(|v| v.as_str()) {
        if !val.trim().is_empty() {
            return val.to_string();
        }
    }

    // 2. settings.json の "prompts" オブジェクト内をチェック
    if let Some(prompts_obj) = settings.get("prompts").and_then(|v| v.as_object()) {
        if let Some(val) = prompts_obj.get(key).and_then(|v| v.as_str()) {
            if !val.trim().is_empty() {
                return val.to_string();
            }
        }
    }

    // 3. デフォルト定義を返す
    for def in PROMPT_DEFINITIONS {
        if def.id == key {
            return def.default.trim().to_string();
        }
    }

    String::new()
}

/// 生成時にプロンプトへ動的な値を注入する。
/// `{user_name}` は設定 (`user_name`) で指定された配信者（プレイヤー）名に
/// 置換される。未設定・空白の場合は汎用的な「配信者」を使うため、
/// カスタムプロンプトに生の `{user_name}` が残らない。
/// それ以外のプレースホルダー（例: `{text}`）は各呼び出し箇所の専用処理が
/// 担うため、ここでは触らない。
pub fn apply_prompt_placeholders(prompt: &str, user_name: &str) -> String {
    let trimmed = user_name.trim();
    let name = if trimmed.is_empty() {
        "配信者"
    } else {
        trimmed
    };
    prompt.replace("{user_name}", name)
}

/// 全プロンプトのデータを取得（UI 設定画面用）
pub fn get_all_prompts(root_dir: &Path) -> Vec<PromptItem> {
    let mut items = Vec::new();
    for def in PROMPT_DEFINITIONS {
        let current_val = get_prompt(root_dir, def.id);
        let is_mod = current_val.trim() != def.default.trim();
        items.push(PromptItem {
            id: def.id.to_string(),
            title: def.title.to_string(),
            category: def.category.to_string(),
            icon: def.icon.to_string(),
            description: def.description.to_string(),
            default: def.default.trim().to_string(),
            value: current_val,
            is_modified: is_mod,
        });
    }
    items
}

/// プロンプトを settings.json に保存
pub fn save_prompt_value(root_dir: &Path, id: &str, value: &str) -> Result<(), String> {
    let mut current_settings = crate::settings::load_settings_file(root_dir);

    // トップレベルと prompts 両方を更新して同期を維持
    if id == "system_instruction_character" {
        if let Value::Object(ref mut map) = current_settings {
            map.insert(
                "system_prompt".to_string(),
                Value::String(value.to_string()),
            );
        }
    }

    if let Value::Object(ref mut map) = current_settings {
        let prompts_val = map
            .entry("prompts".to_string())
            .or_insert_with(|| Value::Object(serde_json::Map::new()));
        if let Value::Object(ref mut p_map) = prompts_val {
            p_map.insert(id.to_string(), Value::String(value.to_string()));
        }
        map.insert(id.to_string(), Value::String(value.to_string()));
    }

    let settings_path = root_dir.join("settings.json");
    let pretty_str = serde_json::to_string_pretty(&current_settings).map_err(|e| e.to_string())?;
    std::fs::write(&settings_path, pretty_str).map_err(|e| e.to_string())?;
    Ok(())
}

/// プロンプトをデフォルトにリセット
pub fn reset_prompt_value(root_dir: &Path, id: &str) -> Result<(), String> {
    for def in PROMPT_DEFINITIONS {
        if def.id == id {
            return save_prompt_value(root_dir, id, def.default.trim());
        }
    }
    Err(format!("Unknown prompt id: {}", id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholders_replace_every_user_name_occurrence() {
        let rendered = apply_prompt_placeholders(
            "配信者（プレイヤー）のお名前は「{user_name}」さんです。呼びかける場合は「{user_name}さん」と呼びます。",
            "こうた",
        );
        assert!(rendered.contains("こうた"));
        assert!(!rendered.contains("{user_name}"));
        // Both the profile sentence and the address example are injected.
        assert_eq!(rendered.matches("こうた").count(), 2);
    }

    #[test]
    fn empty_user_name_falls_back_to_a_generic_streamer_name() {
        for empty in ["", "   "] {
            let rendered = apply_prompt_placeholders("ねえ{user_name}さん", empty);
            assert_eq!(rendered, "ねえ配信者さん");
            assert!(!rendered.contains("{user_name}"));
        }
    }

    #[test]
    fn user_name_is_trimmed_before_injection() {
        assert_eq!(
            apply_prompt_placeholders("{user_name}さん", "  こうた  "),
            "こうたさん"
        );
    }

    #[test]
    fn other_placeholders_are_left_for_their_own_call_sites() {
        let rendered = apply_prompt_placeholders("発言: {text} / 名前: {user_name}", "こうた");
        assert_eq!(rendered, "発言: {text} / 名前: こうた");
    }

    #[test]
    fn auto_commentary_prompt_fully_resolves_the_placeholder() {
        // Contract: the shipped auto commentary template only relies on
        // {user_name}; rendering it must leave no raw placeholder behind.
        let rendered = apply_prompt_placeholders(AUTO_COMMENTARY_PROMPT, "こうた");
        assert!(!rendered.contains("{user_name}"));
        assert!(rendered.matches("こうた").count() >= 2);
    }
}
