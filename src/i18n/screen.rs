//! What the full-screen panel says.
//!
//! Lines that come and go are written in lower case, like the rest of the
//! program's output. Titles, labels, and anything with a full stop are not.

use crate::messages;

messages! {
    // -- cards -------------------------------------------------------------

    fn card_damaged() =>
        en: "unreadable",
        zh_hans: "无法读取",
        zh_hant: "無法讀取",
        ja: "読取不可";

    fn card_damaged_about() =>
        en: "this account is damaged. /doctor has the details",
        zh_hans: "这个账号的数据已损坏，输入 /doctor 查看详情",
        zh_hant: "這個帳號的資料已損壞，輸入 /doctor 查看詳情",
        ja: "アカウントが破損しています。/doctor で詳細を確認できます";

    // Shown exactly as it is, or the name in it might get a capital as well.
    fn copied_short(name: &str) =>
        en: "Copied {name}",
        zh_hans: "已复制 {name}",
        zh_hant: "已複製 {name}",
        ja: "{name} をコピーしました";

    fn the_key_of(name: &str) =>
        en: "the key of {name}",
        zh_hans: "{name} 的密钥",
        zh_hant: "{name} 的金鑰",
        ja: "{name} のシークレット";

    fn the_link_of(name: &str) =>
        en: "the key link of {name}",
        zh_hans: "{name} 的密钥链接",
        zh_hant: "{name} 的金鑰連結",
        ja: "{name} のリンク";

    fn cleared_in(seconds: u64) =>
        en: "clears in {seconds}s",
        zh_hans: "{seconds} 秒后清空",
        zh_hant: "{seconds} 秒後清空",
        ja: "{seconds} 秒後に消去";

    fn sent_to_terminal() =>
        en: "won't be cleared",
        zh_hans: "不会自动清空",
        zh_hant: "不會自動清空",
        ja: "自動消去なし";

    fn clipboard_cleared() =>
        en: "clipboard cleared",
        zh_hans: "剪贴板已清空",
        zh_hant: "剪貼簿已清空",
        ja: "クリップボードを消去しました";

    fn account_gone(name: &str) =>
        en: "no longer in the vault: {name}",
        zh_hans: "“{name}”已经不在保险库里了",
        zh_hant: "「{name}」已經不在保險庫裡了",
        ja: "{name} はもう保管庫にありません";

    fn shown_of(shown: usize, total: usize) =>
        en: "{shown} of {total}",
        zh_hans: "{shown} / {total}",
        zh_hant: "{shown} / {total}",
        ja: "{shown} / {total}";
}

messages! {
    // -- the panel ---------------------------------------------------------

    fn line_hint() =>
        en: "type to search, / for commands",
        zh_hans: "输入文字即可搜索，按 / 打开命令",
        zh_hant: "輸入文字即可搜尋，按 / 開啟指令",
        ja: "入力して検索、/ でコマンド";

    fn line_hint_empty() =>
        en: "paste a link, or / for commands",
        zh_hans: "粘贴链接，或按 / 打开命令",
        zh_hant: "貼上連結，或按 / 開啟指令",
        ja: "リンクを貼り付け、/ でコマンド";

    fn hint_copy() =>
        en: "copy",
        zh_hans: "复制",
        zh_hant: "複製",
        ja: "コピー";

    fn hint_more() =>
        en: "more",
        zh_hans: "更多",
        zh_hant: "更多",
        ja: "その他";

    fn hint_commands() =>
        en: "commands",
        zh_hans: "命令",
        zh_hant: "指令",
        ja: "コマンド";

    fn hint_help() =>
        en: "help",
        zh_hans: "帮助",
        zh_hant: "說明",
        ja: "ヘルプ";

    fn hint_leave() =>
        en: "leave",
        zh_hans: "退出",
        zh_hant: "離開",
        ja: "終了";

    fn hint_run() =>
        en: "run",
        zh_hans: "执行",
        zh_hant: "執行",
        ja: "実行";

    fn hint_choose() =>
        en: "choose",
        zh_hans: "选择",
        zh_hant: "選擇",
        ja: "選択";

    fn hint_complete() =>
        en: "complete",
        zh_hans: "补全",
        zh_hant: "補完",
        ja: "補完";

    fn hint_close() =>
        en: "close",
        zh_hans: "关闭",
        zh_hant: "關閉",
        ja: "閉じる";

    fn hint_clear() =>
        en: "clear",
        zh_hans: "清除",
        zh_hant: "清除",
        ja: "クリア";

    fn hint_import() =>
        en: "import",
        zh_hans: "导入",
        zh_hant: "匯入",
        ja: "インポート";

    fn hint_next() =>
        en: "next",
        zh_hans: "下一项",
        zh_hant: "下一欄",
        ja: "次へ";

    fn hint_move() =>
        en: "move",
        zh_hans: "移动",
        zh_hant: "移動",
        ja: "移動";

    fn hint_change() =>
        en: "change",
        zh_hans: "更改",
        zh_hant: "變更",
        ja: "変更";

    fn hint_tick() =>
        en: "tick",
        zh_hans: "勾选",
        zh_hant: "勾選",
        ja: "チェック";

    fn hint_untick() =>
        en: "untick",
        zh_hans: "取消勾选",
        zh_hant: "取消勾選",
        ja: "チェックを外す";

    fn hint_scroll() =>
        en: "scroll",
        zh_hans: "滚动",
        zh_hant: "捲動",
        ja: "スクロール";

    fn key_space() =>
        en: "Space",
        zh_hans: "空格键",
        zh_hant: "空白鍵",
        ja: "スペース";

    fn press_again(key: &str) =>
        en: "press {key} again to leave",
        zh_hans: "再按一次 {key} 退出",
        zh_hant: "再按一次 {key} 離開",
        ja: "もう一度 {key} で終了";

    fn locks_in(seconds: u64) =>
        en: "locks in {seconds}s",
        zh_hans: "{seconds} 秒后锁定",
        zh_hant: "{seconds} 秒後鎖定",
        ja: "{seconds} 秒後にロック";

    fn locked_after(time: &str) =>
        en: "Locked after {time} without activity.",
        zh_hans: "闲置 {time}后自动锁定了。",
        zh_hant: "閒置 {time}後自動鎖定了。",
        ja: "{time}操作がなかったため、ロックしました。";

    fn window_too_small() =>
        en: "the window is too small",
        zh_hans: "窗口太小了",
        zh_hant: "視窗太小了",
        ja: "画面が小さすぎます";

    fn window_needs(width: u16, height: u16) =>
        en: "it takes {width}×{height}",
        zh_hans: "至少要 {width}×{height}",
        zh_hant: "至少要 {width}×{height}",
        ja: "{width}×{height} 以上必要です";

    fn empty_title() =>
        en: "No accounts yet",
        zh_hans: "还没有任何账号",
        zh_hant: "還沒有任何帳號",
        ja: "アカウントがまだありません";

    fn empty_about() =>
        en: "Drop a QR code image here, paste a link, or start with one of these.",
        zh_hans: "把二维码图片拖进来、粘贴链接，或从下面开始。",
        zh_hant: "把 QR code 圖片拖進來、貼上連結，或從下面開始。",
        ja: "QR コード画像をドロップするか、リンクを貼り付けるか、下から始めてください。";

    fn nothing_matches(text: &str) =>
        en: "Nothing matches “{text}”",
        zh_hans: "找不到“{text}”",
        zh_hant: "找不到「{text}」",
        ja: "「{text}」は見つかりません";

    fn nothing_matches_about() =>
        en: "Press Esc to clear the search.",
        zh_hans: "按 Esc 清除搜索。",
        zh_hant: "按 Esc 清除搜尋。",
        ja: "Esc で検索をクリアします。";

    fn panel_needs_terminal() =>
        en: "the panel needs a terminal to draw on. In a script, use `neko-auth ls` or `neko-auth get <account>`.",
        zh_hans: "面板需要在终端里运行。写在脚本里时，请改用 `neko-auth ls` 或 `neko-auth get <账号>`。",
        zh_hant: "面板需要在終端機裡執行。寫在指令碼裡時，請改用 `neko-auth ls` 或 `neko-auth get <帳號>`。",
        ja: "パネルの表示には端末が必要です。スクリプトでは `neko-auth ls` か `neko-auth get <アカウント>` を使ってください。";
}

messages! {
    // -- commands ----------------------------------------------------------

    fn do_add() =>
        en: "add an account by hand",
        zh_hans: "手动添加账号",
        zh_hant: "手動新增帳號",
        ja: "アカウントを手動で追加";

    fn do_import() =>
        en: "import QR images, links, or files",
        zh_hans: "导入二维码图片、链接或文件",
        zh_hant: "匯入 QR code 圖片、連結或檔案",
        ja: "QR 画像・リンク・ファイルから取り込む";

    fn do_show() =>
        en: "see an account's details",
        zh_hans: "查看账号详细信息",
        zh_hant: "查看帳號詳細資料",
        ja: "アカウントの詳細を表示";

    fn do_rename() =>
        en: "rename an account",
        zh_hans: "重命名账号",
        zh_hant: "重新命名帳號",
        ja: "アカウント名を変更";

    fn do_delete() =>
        en: "delete an account",
        zh_hans: "删除账号",
        zh_hant: "刪除帳號",
        ja: "アカウントを削除";

    fn do_reveal() =>
        en: "show an account's secret key",
        zh_hans: "显示账号的密钥",
        zh_hant: "顯示帳號的金鑰",
        ja: "アカウントのシークレットを表示";

    fn do_export() =>
        en: "write a backup file",
        zh_hans: "导出备份文件",
        zh_hant: "匯出備份檔案",
        ja: "バックアップファイルを書き出す";

    fn do_restore() =>
        en: "bring accounts back from a backup",
        zh_hans: "从备份恢复账号",
        zh_hant: "從備份還原帳號",
        ja: "バックアップからアカウントを復元";

    fn do_settings() =>
        en: "change settings",
        zh_hans: "修改设置",
        zh_hant: "調整設定",
        ja: "設定を変更";

    fn do_language() =>
        en: "switch language",
        zh_hans: "切换语言",
        zh_hant: "切換語言",
        ja: "言語を変更";

    fn do_password() =>
        en: "change the email or password",
        zh_hans: "修改邮箱或密码",
        zh_hant: "變更電子郵件或密碼",
        ja: "メールアドレスやパスワードを変更";

    fn do_checkup() =>
        en: "check the vault for damage",
        zh_hans: "检查保险库是否损坏",
        zh_hant: "檢查保險庫是否損壞",
        ja: "保管庫の破損を確認";

    fn do_lock() =>
        en: "lock now",
        zh_hans: "立即锁定",
        zh_hant: "立即鎖定",
        ja: "今すぐロック";

    fn do_help() =>
        en: "see what the keys do",
        zh_hans: "查看按键说明",
        zh_hant: "查看按鍵說明",
        ja: "キー操作を確認";

    fn do_leave() =>
        en: "leave",
        zh_hans: "退出",
        zh_hant: "離開",
        ja: "終了";

    fn act_copy() =>
        en: "Copy the code",
        zh_hans: "复制验证码",
        zh_hant: "複製驗證碼",
        ja: "コードをコピー";

    fn act_next() =>
        en: "Next code",
        zh_hans: "下一个验证码",
        zh_hant: "下一組驗證碼",
        ja: "次のコード";

    fn act_details() =>
        en: "Details",
        zh_hans: "详细信息",
        zh_hant: "詳細資料",
        ja: "詳細";

    fn act_rename() =>
        en: "Rename",
        zh_hans: "重命名",
        zh_hant: "重新命名",
        ja: "名前を変更";

    fn act_reveal() =>
        en: "Show the secret key",
        zh_hans: "显示密钥",
        zh_hant: "顯示金鑰",
        ja: "シークレットを表示";

    fn act_delete() =>
        en: "Delete",
        zh_hans: "删除",
        zh_hant: "刪除",
        ja: "削除";
}

messages! {
    // -- buttons -----------------------------------------------------------

    fn button_unlock() =>
        en: "Unlock",
        zh_hans: "解锁",
        zh_hant: "解鎖",
        ja: "ロック解除";

    fn button_leave() =>
        en: "Leave",
        zh_hans: "退出",
        zh_hant: "離開",
        ja: "終了";

    fn button_cancel() =>
        en: "Cancel",
        zh_hans: "取消",
        zh_hant: "取消",
        ja: "キャンセル";

    fn button_create() =>
        en: "Create",
        zh_hans: "创建",
        zh_hant: "建立",
        ja: "作成";

    fn button_noted() =>
        en: "Got it",
        zh_hans: "知道了",
        zh_hant: "我知道了",
        ja: "了解";

    fn button_check() =>
        en: "Check it",
        zh_hans: "检查",
        zh_hant: "檢查",
        ja: "チェック";

    fn button_add() =>
        en: "Add",
        zh_hans: "添加",
        zh_hant: "新增",
        ja: "追加";

    fn button_save() =>
        en: "Save",
        zh_hans: "保存",
        zh_hant: "儲存",
        ja: "保存";

    fn button_delete() =>
        en: "Delete",
        zh_hans: "删除",
        zh_hant: "刪除",
        ja: "削除";

    fn button_close() =>
        en: "Close",
        zh_hans: "关闭",
        zh_hant: "關閉",
        ja: "閉じる";

    fn button_import() =>
        en: "Import",
        zh_hans: "导入",
        zh_hant: "匯入",
        ja: "インポート";

    fn button_export() =>
        en: "Export",
        zh_hans: "导出",
        zh_hant: "匯出",
        ja: "エクスポート";

    fn button_restore() =>
        en: "Open",
        zh_hans: "打开",
        zh_hant: "開啟",
        ja: "開く";

    fn button_change() =>
        en: "Change",
        zh_hans: "修改",
        zh_hant: "變更",
        ja: "変更";

    fn button_continue() =>
        en: "Continue",
        zh_hans: "继续",
        zh_hant: "繼續",
        ja: "続行";

    fn button_reveal() =>
        en: "Show",
        zh_hans: "显示",
        zh_hant: "顯示",
        ja: "表示";

    fn button_copy_link() =>
        en: "Copy link",
        zh_hans: "复制链接",
        zh_hant: "複製連結",
        ja: "リンクをコピー";

    fn button_copy_key() =>
        en: "Copy key",
        zh_hans: "复制密钥",
        zh_hant: "複製金鑰",
        ja: "シークレットをコピー";
}

messages! {
    // -- busy --------------------------------------------------------------

    fn unlocking() =>
        en: "unlocking",
        zh_hans: "正在解锁",
        zh_hant: "正在解鎖",
        ja: "ロック解除中";

    fn creating_vault() =>
        en: "creating the vault",
        zh_hans: "正在创建保险库",
        zh_hant: "正在建立保險庫",
        ja: "保管庫を作成中";

    fn checking() =>
        en: "checking the current password",
        zh_hans: "正在核对当前密码",
        zh_hant: "正在核對目前的密碼",
        ja: "現在のパスワードを確認中";

    fn changing() =>
        en: "changing the password",
        zh_hans: "正在修改密码",
        zh_hant: "正在變更密碼",
        ja: "パスワードを変更中";

    fn saving() =>
        en: "saving",
        zh_hans: "正在保存",
        zh_hant: "正在儲存",
        ja: "保存中";

    fn reading_images() =>
        en: "reading the images",
        zh_hans: "正在读取图片",
        zh_hant: "正在讀取圖片",
        ja: "画像を読み込み中";

    fn reading_backup() =>
        en: "opening the backup",
        zh_hans: "正在打开备份",
        zh_hant: "正在開啟備份",
        ja: "バックアップを読み込み中";

    fn writing_backup() =>
        en: "writing the backup",
        zh_hans: "正在写入备份",
        zh_hant: "正在寫入備份",
        ja: "バックアップを書き出し中";
}

messages! {
    // -- the way in --------------------------------------------------------

    fn welcome_title() =>
        en: "Welcome to neko-auth",
        zh_hans: "欢迎使用 neko-auth",
        zh_hant: "歡迎使用 neko-auth",
        ja: "neko-auth へようこそ";

    fn welcome_intro() =>
        en: "An email and a password together open your vault.",
        zh_hans: "邮箱和密码合在一起，就是保险库的钥匙。",
        zh_hant: "電子郵件和密碼合起來，就是保險庫的鑰匙。",
        ja: "メールアドレスとパスワードの両方で保管庫を開きます。";

    fn welcome_warning() =>
        en: "Neither is stored or can be reset. Forget one of them, and the vault stays shut for good.",
        zh_hans: "两者都不会保存，也无法重置。忘了其中一个，保险库就永远打不开。",
        zh_hant: "兩者都不會存在任何地方，也無法重設。忘了其中一個，保險庫就永遠打不開。",
        ja: "どちらも保存されず、リセットできません。片方でも忘れると、保管庫は二度と開けません。";

    fn remember_title() =>
        en: "Write this down",
        zh_hans: "请把这个记下来",
        zh_hant: "請把這個記下來",
        ja: "これを控えてください";

    fn remember_note() =>
        en: "Unlocking needs this address exactly as shown. The vault does not store it, so keep it together with your password.",
        zh_hans: "解锁时需要输入一模一样的邮箱。保险库不会保存它，请和密码一起收好。",
        zh_hant: "解鎖時要輸入一模一樣的電子郵件。保險庫不會保存它，請和密碼一起收好。",
        ja: "ロック解除には表示どおりのアドレスが必要です。保管庫に保存されないため、パスワードと一緒に控えてください。";

    fn odd_email() =>
        en: "It does not look like an email address. It will do, as long as you remember exactly what you typed.",
        zh_hans: "这看起来不像邮箱。这样也能用，但一定要记住自己输入了什么。",
        zh_hant: "這看起來不像電子郵件。這樣也能用，但一定要記得自己打了什麼。",
        ja: "メールアドレスの形ではないようです。このままでも使えますが、入力したとおりに覚えておいてください。";

    fn unlock_email_placeholder() =>
        en: "the address you set up the vault with",
        zh_hans: "创建保险库时用的邮箱",
        zh_hant: "建立保險庫時用的電子郵件",
        ja: "保管庫作成時のメールアドレス";

    fn email_needed() =>
        en: "type the email first",
        zh_hans: "请输入邮箱",
        zh_hant: "請輸入電子郵件",
        ja: "メールアドレスを入力してください";

    fn password_needed() =>
        en: "type the password first",
        zh_hans: "请输入密码",
        zh_hant: "請輸入密碼",
        ja: "パスワードを入力してください";

    fn label_email() =>
        en: "Email",
        zh_hans: "邮箱",
        zh_hant: "電子郵件",
        ja: "メールアドレス";

    fn label_password() =>
        en: "Password",
        zh_hans: "密码",
        zh_hant: "密碼",
        ja: "パスワード";

    fn label_new_email() =>
        en: "New email",
        zh_hans: "新邮箱",
        zh_hant: "新的電子郵件",
        ja: "新しいメールアドレス";

    fn label_new_password() =>
        en: "New password",
        zh_hans: "新密码",
        zh_hant: "新的密碼",
        ja: "新しいパスワード";

    fn label_current_email() =>
        en: "Current email",
        zh_hans: "当前邮箱",
        zh_hant: "目前的電子郵件",
        ja: "現在のメールアドレス";

    fn label_current_password() =>
        en: "Current password",
        zh_hans: "当前密码",
        zh_hant: "目前的密碼",
        ja: "現在のパスワード";

    fn label_again() =>
        en: "Once more",
        zh_hans: "再输入一次",
        zh_hant: "再輸入一次",
        ja: "もう一度入力";

    fn at_least_characters(count: usize) =>
        en: "at least {count} characters",
        zh_hans: "至少 {count} 个字符",
        zh_hant: "至少 {count} 個字元",
        ja: "{count} 文字以上";

    fn characters_short(count: usize) =>
        en: "{count} more to go",
        zh_hans: "还差 {count} 个字符",
        zh_hant: "還差 {count} 個字元",
        ja: "あと {count} 文字";

    fn same_as_now() =>
        en: "leave empty to keep it",
        zh_hans: "留空表示不变",
        zh_hant: "留空表示不變",
        ja: "空欄なら変更なし";

    fn nothing_to_change() =>
        en: "type a new email, a new password, or both",
        zh_hans: "请填写新邮箱或新密码",
        zh_hant: "請填寫新的電子郵件或新的密碼",
        ja: "新しいメールアドレスかパスワードを入力してください";

    fn notice_title() =>
        en: "Please read this",
        zh_hans: "请注意",
        zh_hant: "請注意",
        ja: "ご注意ください";

    fn vault_not_as_left() =>
        en: "The vault is not the way it was left. The file may be damaged, accounts may have been removed, or an older copy may have been put in its place.",
        zh_hans: "保险库和上次关闭时不一样：文件可能已损坏、有账号被删除，或被换成了更早的副本。",
        zh_hant: "保險庫和上次關閉時不一樣：檔案可能損壞、有帳號被刪除，或被換成了更早的副本。",
        ja: "保管庫が前回終了時と異なります。ファイルが破損したか、アカウントが削除されたか、古い複製に差し替えられた可能性があります。";
}

messages! {
    // -- accounts ----------------------------------------------------------

    fn add_title() =>
        en: "Add account",
        zh_hans: "添加账号",
        zh_hant: "新增帳號",
        ja: "アカウントを追加";

    fn label_secret() =>
        en: "Secret key",
        zh_hans: "密钥",
        zh_hant: "金鑰",
        ja: "シークレット";

    fn eg_secret() =>
        en: "paste a key or an otpauth:// link",
        zh_hans: "粘贴密钥或 otpauth:// 链接",
        zh_hant: "貼上金鑰或 otpauth:// 連結",
        ja: "シークレットか otpauth:// リンク";

    fn show_key() =>
        en: "show",
        zh_hans: "显示",
        zh_hant: "顯示",
        ja: "表示";

    fn hide_key() =>
        en: "hide",
        zh_hans: "隐藏",
        zh_hant: "隱藏",
        ja: "隠す";

    fn about_secret() =>
        en: "Sites show it next to the QR code, often under “can't scan it?”",
        zh_hans: "网站通常把它放在二维码旁边，或在“无法扫描？”里面。",
        zh_hant: "網站通常把它放在 QR code 旁邊，或「無法掃描？」裡面。",
        ja: "QR コードの横や「スキャンできない場合」などに表示されます。";

    fn label_issuer() =>
        en: "Service",
        zh_hans: "服务",
        zh_hant: "服務",
        ja: "サービス";

    fn label_account() =>
        en: "Account",
        zh_hans: "账号",
        zh_hant: "帳號",
        ja: "アカウント";

    fn label_more() =>
        en: "More options",
        zh_hans: "更多选项",
        zh_hant: "進階選項",
        ja: "詳細オプション";

    fn about_more() =>
        en: "only if the site asks for them",
        zh_hans: "网站有特别要求时才需要",
        zh_hant: "網站有特別要求時才需要",
        ja: "サイトから指定がある場合のみ";

    fn label_digits() =>
        en: "Digits",
        zh_hans: "位数",
        zh_hant: "位數",
        ja: "桁数";

    fn label_period() =>
        en: "Changes every",
        zh_hans: "刷新间隔",
        zh_hant: "更新間隔",
        ja: "更新間隔";

    fn label_algorithm() =>
        en: "Algorithm",
        zh_hans: "算法",
        zh_hant: "演算法",
        ja: "アルゴリズム";

    fn label_preview() =>
        en: "Code now",
        zh_hans: "当前验证码",
        zh_hant: "目前驗證碼",
        ja: "現在のコード";

    fn preview_waiting() =>
        en: "appears here once there is a key",
        zh_hans: "填入密钥后会显示在这里",
        zh_hant: "填入金鑰後會顯示在這裡",
        ja: "シークレットを入力すると表示";

    fn preview_invalid() =>
        en: "not a complete key yet",
        zh_hans: "密钥还不完整",
        zh_hant: "金鑰還不完整",
        ja: "シークレットがまだ不完全です";

    fn preview_strange(mark: &str) =>
        en: "there is no “{mark}” in any key",
        zh_hans: "密钥里不会有“{mark}”",
        zh_hant: "金鑰裡不會有「{mark}」",
        ja: "「{mark}」は使えない文字です";

    fn name_needed() =>
        en: "give it a name: a service, an account, or both",
        zh_hans: "请至少填写服务或账号其中一项",
        zh_hant: "請至少填寫服務或帳號其中一項",
        ja: "サービスかアカウントを入力してください";

    fn key_needed() =>
        en: "paste or type the key first",
        zh_hans: "请粘贴或输入密钥",
        zh_hant: "請貼上或輸入金鑰",
        ja: "シークレットを貼り付けるか、入力してください";

    fn duplicate_again(name: &str) =>
        en: "you already have {name}. Press Enter again to add it anyway.",
        zh_hans: "已经有 {name} 了。再按一次 Enter 仍会添加。",
        zh_hant: "已經有 {name} 了。再按一次 Enter 仍會新增。",
        ja: "{name} はすでにあります。もう一度 Enter で追加します。";

    fn link_was_mended() =>
        en: "The link came in pieces, and has been put back together. Check that the site accepts the code before you rely on it.",
        zh_hans: "链接断成了好几截，已经重新接上。请先确认网站接受这个验证码，再放心使用。",
        zh_hant: "連結斷成了好幾截，已經接回來了。請先確認網站接受這組驗證碼，再放心使用。",
        ja: "リンクが途中で切れていたため、つなぎ直しました。サイトでコードが通ることを確認してからお使いください。";

    fn added_named(name: &str) =>
        en: "added {name}",
        zh_hans: "已添加 {name}",
        zh_hant: "已新增 {name}",
        ja: "{name} を追加しました";

    fn added_many(accounts: &str) =>
        en: "added {accounts}",
        zh_hans: "已添加 {accounts}",
        zh_hant: "已新增 {accounts}",
        ja: "{accounts}を追加しました";

    fn backup_reminder() =>
        en: "Now make a backup with /export. If this computer dies, it is the only way back in.",
        zh_hans: "现在请用 /export 做一份备份；万一这台电脑坏了，只有它能救回来。",
        zh_hant: "接著請用 /export 做一份備份；萬一這台電腦壞了，只有它能救回來。",
        ja: "/export でバックアップを作成してください。この PC が故障したら、復旧手段はそれだけです。";

    fn rename_title() =>
        en: "Rename account",
        zh_hans: "重命名账号",
        zh_hant: "重新命名帳號",
        ja: "アカウント名を変更";

    fn delete_title() =>
        en: "Delete account",
        zh_hans: "删除账号",
        zh_hant: "刪除帳號",
        ja: "アカウントを削除";

    fn details_title() =>
        en: "Account details",
        zh_hans: "账号详细信息",
        zh_hant: "帳號詳細資料",
        ja: "アカウントの詳細";

    fn label_kind() =>
        en: "Type",
        zh_hans: "类型",
        zh_hant: "類型",
        ja: "種類";

    fn changes_every(seconds: u32) =>
        en: "changes every {seconds}s",
        zh_hans: "每 {seconds} 秒刷新",
        zh_hant: "每 {seconds} 秒更新",
        ja: "{seconds} 秒ごとに更新";

    fn counter_at(counter: u64) =>
        en: "counter-based, at {counter}",
        zh_hans: "计数式，当前计数 {counter}",
        zh_hant: "計數式，目前計數 {counter}",
        ja: "カウンター式 (現在 {counter})";

    fn label_created() =>
        en: "Added",
        zh_hans: "添加时间",
        zh_hant: "新增時間",
        ja: "追加日時";

    fn label_updated() =>
        en: "Changed",
        zh_hans: "修改时间",
        zh_hant: "修改時間",
        ja: "更新日時";

    fn label_notes() =>
        en: "Notes",
        zh_hans: "备注",
        zh_hant: "備註",
        ja: "メモ";

    fn label_link() =>
        en: "Link",
        zh_hans: "链接",
        zh_hant: "連結",
        ja: "リンク";

    fn reveal_title() =>
        en: "Show secret key",
        zh_hans: "显示密钥",
        zh_hant: "顯示金鑰",
        ja: "シークレットを表示";

    fn reveal_careful() =>
        en: "Anyone who has this key can make the same codes, for good.",
        zh_hans: "拿到这组密钥的人，永远都能生成同样的验证码。",
        zh_hant: "拿到這組金鑰的人，永遠都能產生同樣的驗證碼。",
        ja: "このシークレットを持つ人は、ずっと同じコードを生成できます。";

    fn label_type_word(word: &str) =>
        en: "Type {word} to go on",
        zh_hans: "输入 {word} 以继续",
        zh_hant: "輸入 {word} 以繼續",
        ja: "{word} と入力して続行";

    fn type_exactly(word: &str) =>
        en: "type {word}, in capitals, to go on",
        zh_hans: "请输入大写的 {word} 才能继续",
        zh_hant: "請輸入大寫的 {word} 才能繼續",
        ja: "続けるには、大文字で {word} と入力してください";
}

messages! {
    // -- import, export ----------------------------------------------------

    fn import_title() =>
        en: "Import accounts",
        zh_hans: "导入账号",
        zh_hant: "匯入帳號",
        ja: "アカウントをインポート";

    fn import_intro() =>
        en: "Paste a link, or type the path of a QR code image, a list of links, or a backup. Dropping a file here works too.",
        zh_hans: "粘贴链接，或输入二维码图片、链接清单、备份文件的路径；也可以直接把文件拖进来。",
        zh_hant: "貼上連結，或輸入 QR code 圖片、連結清單、備份檔案的路徑；也可以直接把檔案拖進來。",
        ja: "リンクを貼り付けるか、QR コード画像・リンク一覧・バックアップのパスを入力してください。ファイルのドロップもできます。";

    fn label_from() =>
        en: "From",
        zh_hans: "来源",
        zh_hant: "來源",
        ja: "取り込み元";

    fn eg_from() =>
        en: "a link, or a path like ~/Desktop/qr.png",
        zh_hans: "链接，或 ~/Desktop/qr.png 这样的路径",
        zh_hant: "連結，或 ~/Desktop/qr.png 這樣的路徑",
        ja: "リンク、または ~/Desktop/qr.png";

    fn import_google() =>
        en: "From Google Authenticator: choose Transfer accounts, then Export accounts, take a picture of the QR code, and drop it here as a PNG or JPEG.",
        zh_hans: "从谷歌验证器迁移：选“转移账号”再选“导出账号”，把二维码拍下来，再把照片（PNG 或 JPEG）拖进来。",
        zh_hant: "從 Google Authenticator 搬過來：選「轉移帳戶」再選「匯出帳戶」，把 QR code 拍下來，再把照片（PNG 或 JPEG）拖進來。",
        ja: "Google Authenticator から移すときは、「アカウントを移行」→「アカウントのエクスポート」を選び、QR コードを撮影して、その写真 (PNG か JPEG) をここにドロップしてください。";

    fn source_not_found() =>
        en: "that is neither a link nor a file that exists",
        zh_hans: "这不是链接，也找不到这个文件",
        zh_hant: "這不是連結，也找不到這個檔案",
        ja: "リンクではなく、ファイルも見つかりません";

    fn source_needed() =>
        en: "paste a link, or say which file",
        zh_hans: "请输入链接或文件路径",
        zh_hant: "請輸入連結或檔案路徑",
        ja: "リンクかファイルのパスを入力してください";

    fn found_accounts(accounts: &str) =>
        en: "Found {accounts}. Tick the ones to bring in.",
        zh_hans: "找到 {accounts}，请勾选要导入的项目。",
        zh_hant: "找到 {accounts}，請勾選要匯入的項目。",
        ja: "{accounts}が見つかりました。取り込む項目を選んでください。";

    fn all_here_already(accounts: &str) =>
        en: "All {accounts} are in the vault already. Tick any you want to add once more.",
        zh_hans: "这 {accounts}都已经在保险库里了。想再添加一份的话，请自行勾选。",
        zh_hant: "這 {accounts}都已經在保險庫裡了。想再加一份的話，請自行勾選。",
        ja: "{accounts}はすべて登録済みです。もう一度追加したいものだけ選んでください。";

    fn label_everything() =>
        en: "All of them",
        zh_hans: "全选",
        zh_hant: "全選",
        ja: "すべて選択";

    fn already_here() =>
        en: "already here",
        zh_hans: "已存在",
        zh_hant: "已存在",
        ja: "登録済み";

    fn same_name_above() =>
        en: "same name as above",
        zh_hans: "与上面同名",
        zh_hant: "和上面同名",
        ja: "上と同じ名前";

    fn nothing_chosen() =>
        en: "nothing is ticked: the space bar ticks and unticks",
        zh_hans: "还没有勾选任何项目，请用空格键勾选",
        zh_hant: "還沒有勾選任何項目，請用空白鍵勾選",
        ja: "何も選択されていません。スペースキーで選べます";

    fn export_title() =>
        en: "Export accounts",
        zh_hans: "导出账号",
        zh_hant: "匯出帳號",
        ja: "アカウントをエクスポート";

    fn label_format() =>
        en: "Format",
        zh_hans: "格式",
        zh_hant: "格式",
        ja: "形式";

    fn format_encrypted() =>
        en: "Encrypted backup",
        zh_hans: "加密备份",
        zh_hant: "加密備份",
        ja: "暗号化バックアップ";

    fn format_plain() =>
        en: "Plain text",
        zh_hans: "纯文本",
        zh_hant: "純文字",
        ja: "平文テキスト";

    fn label_save_to() =>
        en: "Save to",
        zh_hans: "保存到",
        zh_hant: "儲存到",
        ja: "保存先";

    fn label_protect_with() =>
        en: "Locked with",
        zh_hans: "保护方式",
        zh_hant: "保護方式",
        ja: "保護方法";

    fn protect_own() =>
        en: "its own password",
        zh_hans: "另设密码",
        zh_hant: "另設密碼",
        ja: "別のパスワード";

    fn protect_same() =>
        en: "the vault's email and password",
        zh_hans: "和保险库相同",
        zh_hant: "和保險庫相同",
        ja: "保管庫と同じ";

    fn about_protect() =>
        en: "With its own password, someone who learns one cannot open the other.",
        zh_hans: "另设密码的话，其中一个泄露也不会牵连另一个。",
        zh_hant: "另設密碼的話，其中一個外洩也不會牽連另一個。",
        ja: "別のパスワードなら、片方が漏れてももう一方は開かれません。";

    fn label_backup_password() =>
        en: "Backup password",
        zh_hans: "备份密码",
        zh_hant: "備份密碼",
        ja: "新しいパスワード";

    fn plain_warning() =>
        en: "The file will hold every key with no encryption at all. Anyone who reads it can make your codes.",
        zh_hans: "文件里的密钥完全没有加密，任何人读到它，都能生成你的验证码。",
        zh_hant: "檔案裡的金鑰完全沒有加密，任何人讀到它，都能產生你的驗證碼。",
        ja: "すべてのシークレットを一切暗号化せずに保存します。読めた人は誰でもコードを生成できます。";

    fn path_needed() =>
        en: "say where to save it",
        zh_hans: "请填写要保存的位置",
        zh_hant: "請填寫要儲存的位置",
        ja: "保存先を入力してください";

    fn overwrite_again(path: &str) =>
        en: "there already is a file at {path}. Press Enter again to replace it.",
        zh_hans: "{path} 已经存在。再按一次 Enter 会覆盖它。",
        zh_hant: "{path} 已經存在。再按一次 Enter 會覆蓋它。",
        ja: "{path} はすでにあります。もう一度 Enter で上書きします。";

    fn folder_again(path: &str) =>
        en: "there is no folder {path} yet. Press Enter again to create it.",
        zh_hans: "还没有 {path} 这个文件夹。再按一次 Enter 就会创建。",
        zh_hant: "還沒有 {path} 這個資料夾。再按一次 Enter 就會建立。",
        ja: "フォルダ {path} はまだありません。もう一度 Enter を押すと作成します。";

    fn restore_title() =>
        en: "Restore from a backup",
        zh_hans: "从备份恢复",
        zh_hant: "從備份還原",
        ja: "バックアップから復元";

    fn label_backup_file() =>
        en: "Backup file",
        zh_hans: "备份文件",
        zh_hant: "備份檔案",
        ja: "ファイル";

    fn file_not_found() =>
        en: "there is no such file",
        zh_hans: "找不到这个文件",
        zh_hant: "找不到這個檔案",
        ja: "ファイルが見つかりません";

    fn backup_needed() =>
        en: "say which file to open",
        zh_hans: "请填写备份文件的路径",
        zh_hant: "請填寫備份檔案的路徑",
        ja: "バックアップファイルのパスを入力してください";

    fn label_opens_with() =>
        en: "Opens with",
        zh_hans: "使用密码",
        zh_hant: "使用密碼",
        ja: "開く方法";

    fn opens_own() =>
        en: "its own password",
        zh_hans: "备份自己的密码",
        zh_hant: "備份自己的密碼",
        ja: "専用のパスワード";

    fn opens_same() =>
        en: "the vault's email and password",
        zh_hans: "保险库的邮箱和密码",
        zh_hant: "保險庫的電子郵件和密碼",
        ja: "保管庫のメールとパスワード";

    fn password_title() =>
        en: "Change email or password",
        zh_hans: "修改邮箱或密码",
        zh_hant: "變更電子郵件或密碼",
        ja: "メールアドレスやパスワードを変更";

    fn checkup_title() =>
        en: "Vault check",
        zh_hans: "保险库检查",
        zh_hant: "保險庫檢查",
        ja: "保管庫のチェック";
}

messages! {
    // -- settings ----------------------------------------------------------

    fn settings_title() =>
        en: "Settings",
        zh_hans: "设置",
        zh_hant: "設定",
        ja: "設定";

    fn settings_saved_to(path: &str) =>
        en: "Changes apply at once and are saved to {path}.",
        zh_hans: "更改会立即生效，并保存到 {path}。",
        zh_hant: "變更會立即生效，並儲存到 {path}。",
        ja: "変更は即時反映され、{path} に保存されます。";

    fn setting_theme() =>
        en: "Theme",
        zh_hans: "主题",
        zh_hant: "外觀",
        ja: "テーマ";

    fn theme_auto() =>
        en: "Auto",
        zh_hans: "自动",
        zh_hant: "自動",
        ja: "自動";

    fn theme_dark() =>
        en: "Dark",
        zh_hans: "深色",
        zh_hant: "深色",
        ja: "ダーク";

    fn theme_light() =>
        en: "Light",
        zh_hans: "浅色",
        zh_hant: "淺色",
        ja: "ライト";

    fn about_theme() =>
        en: "Auto matches the terminal's background.",
        zh_hans: "“自动”会配合终端的背景色。",
        zh_hant: "「自動」會配合終端機的底色。",
        ja: "「自動」は端末の背景色に合わせます。";

    fn setting_language() =>
        en: "Language",
        zh_hans: "语言",
        zh_hant: "語言",
        ja: "言語";

    fn language_auto() =>
        en: "Same as the system",
        zh_hans: "跟随系统",
        zh_hant: "跟隨系統",
        ja: "システムと同じ";

    fn about_language() =>
        en: "Changes the words, never what is in the vault.",
        zh_hans: "只改变界面文字，不影响保险库的内容。",
        zh_hant: "只改變介面文字，不影響保險庫的內容。",
        ja: "表示言語のみ変わり、保管庫の中身はそのままです。";

    fn setting_animations() =>
        en: "Animations",
        zh_hans: "动画效果",
        zh_hant: "動態效果",
        ja: "アニメーション";

    fn about_animations() =>
        en: "Fades, smooth movement, and a cat that blinks.",
        zh_hans: "淡入淡出、平滑移动，还有会眨眼的猫。",
        zh_hant: "淡入淡出、平滑移動，還有會眨眼的貓。",
        ja: "フェード、滑らかな動き、まばたきする猫の演出です。";

    fn setting_lock() =>
        en: "Lock when idle for",
        zh_hans: "闲置锁定",
        zh_hant: "閒置鎖定",
        ja: "自動ロック";

    fn about_lock() =>
        en: "Locks the vault when nobody has touched it for this long.",
        zh_hans: "这么久没有操作，就自动锁定保险库。",
        zh_hant: "這麼久沒有操作，就自動鎖上保險庫。",
        ja: "指定時間操作がないと、保管庫をロックします。";

    fn setting_clear() =>
        en: "Clear clipboard after",
        zh_hans: "清空剪贴板",
        zh_hant: "清空剪貼簿",
        ja: "クリップボード消去";

    fn about_clear() =>
        en: "Takes a copied code off the clipboard again.",
        zh_hans: "时间到了，就把复制的验证码从剪贴板清除。",
        zh_hant: "時間到了，就把複製的驗證碼從剪貼簿移除。",
        ja: "コピーしたコードをクリップボードから自動消去します。";

    fn setting_hide_email() =>
        en: "Hide email",
        zh_hans: "隐藏邮箱",
        zh_hant: "隱藏電子郵件",
        ja: "メールアドレスを隠す";

    fn about_hide_email() =>
        en: "Shows dots instead of the address while it is typed.",
        zh_hans: "输入邮箱时只显示圆点。",
        zh_hant: "輸入電子郵件時只顯示圓點。",
        ja: "入力中はアドレスを点で表示します。";

    fn setting_strength() =>
        en: "Password hardening",
        zh_hans: "密码强化",
        zh_hant: "密碼強化",
        ja: "パスワード強化";

    fn strength_interactive() =>
        en: "Quick",
        zh_hans: "快速",
        zh_hant: "快速",
        ja: "高速";

    fn strength_moderate() =>
        en: "Balanced",
        zh_hans: "均衡",
        zh_hant: "均衡",
        ja: "バランス";

    fn strength_paranoid() =>
        en: "Strongest",
        zh_hans: "最强",
        zh_hant: "最強",
        ja: "最強";

    fn about_strength() =>
        en: "Stronger is slower to guess and slower to unlock. Takes effect when you next change the password.",
        zh_hans: "越强越难被猜中，解锁也越慢。下次修改密码时才会生效。",
        zh_hant: "越強越難被猜中，解鎖也越慢。下次變更密碼時才會套用。",
        ja: "強いほど推測されにくく、ロック解除も遅くなります。次回のパスワード変更時に反映されます。";

    fn switched_on() =>
        en: "On",
        zh_hans: "开",
        zh_hant: "開",
        ja: "オン";

    fn switched_off() =>
        en: "Off",
        zh_hans: "关",
        zh_hant: "關",
        ja: "オフ";

    fn never() =>
        en: "never",
        zh_hans: "永不",
        zh_hant: "永不",
        ja: "なし";

    fn minutes(count: u64) =>
        en: "{count} min",
        zh_hans: "{count} 分钟",
        zh_hant: "{count} 分鐘",
        ja: "{count} 分";

    fn hours(count: u64) =>
        en: "{count} h",
        zh_hans: "{count} 小时",
        zh_hant: "{count} 小時",
        ja: "{count} 時間";
}

messages! {
    // -- help --------------------------------------------------------------

    fn help_title() =>
        en: "Help",
        zh_hans: "帮助",
        zh_hant: "說明",
        ja: "ヘルプ";

    fn key_click() =>
        en: "click",
        zh_hans: "点击",
        zh_hant: "點一下",
        ja: "クリック";

    fn help_click() =>
        en: "copy that code",
        zh_hans: "复制该验证码",
        zh_hant: "複製那組驗證碼",
        ja: "そのコードをコピー";

    fn help_enter() =>
        en: "copy the chosen code",
        zh_hans: "复制选中的验证码",
        zh_hant: "複製選取的驗證碼",
        ja: "選択中のコードをコピー";

    fn key_typing() =>
        en: "typing",
        zh_hans: "直接输入",
        zh_hant: "直接打字",
        ja: "文字入力";

    fn help_typing() =>
        en: "search",
        zh_hans: "搜索账号",
        zh_hant: "搜尋帳號",
        ja: "検索";

    fn help_arrows() =>
        en: "choose another account",
        zh_hans: "切换账号",
        zh_hant: "移動選取",
        ja: "選択を移動";

    fn help_tab() =>
        en: "rename it, delete it, and so on",
        zh_hans: "重命名、删除或查看详情",
        zh_hant: "重新命名、刪除，或看詳細資料",
        ja: "名前の変更、削除、詳細表示など";

    fn help_slash() =>
        en: "everything else: add, import, back up, settings",
        zh_hans: "其他：添加、导入、备份、设置等",
        zh_hant: "其他功能：新增、匯入、備份、設定…",
        ja: "その他: 追加・インポート・バックアップ・設定";

    fn key_dropping() =>
        en: "dropping a file",
        zh_hans: "拖放文件",
        zh_hant: "拖放檔案",
        ja: "ファイルドロップ";

    fn help_dropping() =>
        en: "import images, lists, and backups",
        zh_hans: "导入图片、清单或备份",
        zh_hant: "匯入圖片、清單或備份",
        ja: "画像・一覧・バックアップを取り込む";

    fn help_selecting() =>
        en: "hold it to select text with the mouse",
        zh_hans: "按住它，就能用鼠标选择文字",
        zh_hant: "按住它，就能用滑鼠選取文字",
        ja: "押しながらマウスで文字を選択";

    fn help_escape() =>
        en: "go back, or twice to leave",
        zh_hans: "返回；连按两次退出",
        zh_hant: "返回；連按兩次離開",
        ja: "戻る、2 回押すと終了";

    fn help_offline() =>
        en: "never connects to the network",
        zh_hans: "完全离线，从不联网",
        zh_hant: "完全離線，從不連線",
        ja: "完全オフライン・通信なし";
}
