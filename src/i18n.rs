use serde::{Deserialize, Serialize};
use std::fmt::Display;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Language {
    #[serde(rename = "ja")]
    Japanese,
    #[serde(rename = "en")]
    English,
    #[serde(rename = "zh-hans")]
    SimplifiedChinese,
    #[serde(rename = "zh-hant")]
    TraditionalChinese,
    #[serde(rename = "ko")]
    Korean,
    #[default]
    #[serde(other)]
    System,
}

impl Language {
    pub const CHOICES: [Self; 6] = [
        Self::System,
        Self::Japanese,
        Self::English,
        Self::SimplifiedChinese,
        Self::TraditionalChinese,
        Self::Korean,
    ];

    pub fn choice_label(self, language: Self) -> &'static str {
        match self {
            Self::System => language.text(Text::System),
            Self::Japanese => "日本語",
            Self::English => "English",
            Self::SimplifiedChinese => "简体中文",
            Self::TraditionalChinese => "繁體中文",
            Self::Korean => "한국어",
        }
    }

    pub fn resolve(self, system: Self) -> Self {
        if self == Self::System { system } else { self }
    }

    fn from_tag(tag: &str) -> Self {
        let mut parts = tag.split(['-', '_', '.']);
        match parts
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str()
        {
            "ja" => Self::Japanese,
            "ko" => Self::Korean,
            "zh" => {
                let script_or_region = parts.next().unwrap_or_default().to_ascii_lowercase();
                match script_or_region.as_str() {
                    "hant" | "tw" | "hk" | "mo" | "cht" => Self::TraditionalChinese,
                    _ => Self::SimplifiedChinese,
                }
            }
            _ => Self::English,
        }
    }

    pub fn system() -> Self {
        #[cfg(windows)]
        let tag = windows_display_language();
        #[cfg(not(windows))]
        let tag = ["LC_ALL", "LC_MESSAGES", "LANG"]
            .into_iter()
            .filter_map(|name| std::env::var(name).ok())
            .find(|value| !value.is_empty());

        Self::from_tag(tag.as_deref().unwrap_or_default())
    }

    pub fn format(self, text: Text, value: impl Display) -> String {
        let (before, after) = self
            .text(text)
            .split_once("{}")
            .expect("translation placeholder");
        format!("{before}{value}{after}")
    }
}

#[cfg(windows)]
fn windows_display_language() -> Option<String> {
    use windows::{
        Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME},
        core::PWSTR,
    };

    let mut count = 0;
    let mut length = 0;
    // A null buffer queries the size of the NUL-separated display language list.
    unsafe { GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, None, &mut length) }
        .ok()?;
    let mut buffer = vec![0_u16; length as usize];
    unsafe {
        GetUserPreferredUILanguages(
            MUI_LANGUAGE_NAME,
            &mut count,
            Some(PWSTR(buffer.as_mut_ptr())),
            &mut length,
        )
    }
    .ok()?;
    String::from_utf16(buffer.split(|&unit| unit == 0).next()?).ok()
}

macro_rules! translations {
    ($($key:ident => $ja:literal, $en:literal, $zh_hans:literal, $zh_hant:literal, $ko:literal;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Text {
            $($key,)*
        }

        impl Language {
            pub fn text(self, text: Text) -> &'static str {
                match text {
                    $(Text::$key => match self {
                        Self::Japanese => $ja,
                        Self::English | Self::System => $en,
                        Self::SimplifiedChinese => $zh_hans,
                        Self::TraditionalChinese => $zh_hant,
                        Self::Korean => $ko,
                    },)*
                }
            }
        }

        #[cfg(test)]
        pub(crate) const ALL_TEXT: &[Text] = &[$(Text::$key,)*];
    };
}

// Japanese, English, Simplified Chinese, Traditional Chinese, Korean.
translations! {
    AppTitle => "Plus Keep", "Plus Keep", "Plus Keep", "Plus Keep", "Plus Keep";
    System => "デフォルト（システム）", "Default (system)", "默认（跟随系统）", "預設（跟隨系統）", "기본값(시스템 설정)";
    Language => "言語", "Language", "语言", "語言", "언어";
    Settings => "設定", "Settings", "设置", "設定", "설정";
    Configure => "設定…", "Configure…", "配置…", "設定…", "설정…";
    Save => "保存", "Save", "保存", "儲存", "저장";
    Cancel => "キャンセル", "Cancel", "取消", "取消", "취소";
    Close => "閉じる", "Close", "关闭", "關閉", "닫기";
    Apply => "適用", "Apply", "应用", "套用", "적용";
    ResetDefaults => "デフォルトに戻す", "Restore defaults", "恢复默认设置", "恢復預設值", "기본값 복원";
    ResetTitle => "すべての設定をデフォルトに戻しますか？", "Restore all default settings?", "要恢复所有默认设置吗？", "要將所有設定恢復為預設值嗎？", "모든 설정을 기본값으로 복원할까요?";
    ResetDetails => "登録した心拍計の情報が消去され、接続中の心拍計は切断されます。", "Your saved heart rate monitor will be removed and any active connection will end.", "已保存的心率监测器将被移除，当前连接也会断开。", "已儲存的心率監測器將被移除，目前的連線也會中斷。", "저장된 심박계 정보가 삭제되고 연결 중인 심박계는 연결이 해제됩니다.";
    Reset => "リセット", "Reset", "重置", "重設", "초기화";
    ConfigError => "設定ファイルを読み書きできません", "Unable to read or save settings", "无法读取或保存设置", "無法讀取或儲存設定", "설정을 읽거나 저장할 수 없습니다";
    VrcxAutoLaunch => "VRChat と一緒に起動（VRCX）", "Start with VRChat (VRCX)", "随 VRChat 启动（VRCX）", "隨 VRChat 啟動（VRCX）", "VRChat과 함께 시작(VRCX)";
    VrcxAutoLaunchHint => "自動起動には VRCX の起動が必要です。", "VRCX must be running to start this app with VRChat.", "需要保持 VRCX 运行。", "VRCX 必須保持執行。", "VRCX가 실행 중이어야 합니다.";
    VrcxAutoLaunchUnavailable => "VRCX を一度起動してから、設定を開き直してください。", "Open VRCX once, then reopen these settings.", "请先启动一次 VRCX，再重新打开设置。", "請先啟動一次 VRCX，再重新開啟設定。", "VRCX를 한 번 실행한 후 설정을 다시 열어 주세요.";
    VrcxAutoLaunchError => "VRCX の自動起動設定を変更できません。自動起動フォルダーを確認してください。", "Unable to update auto-launch. Check the VRCX Auto-Launch Folder.", "无法更改自动启动设置，请检查 VRCX 的自动启动文件夹。", "無法變更自動啟動設定，請檢查 VRCX 的自動啟動資料夾。", "자동 시작 설정을 변경할 수 없습니다. VRCX의 자동 시작 폴더를 확인해 주세요.";
    VrcxAutoLaunchReset => "VRCX に登録した自動起動も解除されます。", "This also removes this app from VRCX auto-launch.", "也会取消为此应用设置的 VRCX 自动启动。", "也會取消這個應用程式在 VRCX 的自動啟動設定。", "VRCX에 등록한 이 앱의 자동 시작도 해제됩니다.";
    ColorTheme => "カラーテーマ", "Color theme", "配色主题", "色彩主題", "색상 테마";
    White => "白", "White", "白色", "白色", "흰색";
    Black => "黒", "Black", "黑色", "黑色", "검은색";
    Blue => "青", "Blue", "蓝色", "藍色", "파란색";
    Green => "緑", "Green", "绿色", "綠色", "초록색";
    Pink => "ピンク", "Pink", "粉色", "粉紅色", "분홍색";
    SystemMenu => "システムメニュー", "System menu", "系统菜单", "系統選單", "시스템 메뉴";
    Minimize => "最小化", "Minimize", "最小化", "最小化", "최소화";
    Maximize => "最大化", "Maximize", "最大化", "最大化", "최대화";
    ExternalLinkTitle => "外部リンクを開く", "Open external link", "打开外部链接", "開啟外部連結", "외부 링크 열기";
    Open => "開く", "Open", "打开", "開啟", "열기";
    Copy => "コピー", "Copy", "复制", "複製", "복사";
    Copied => "コピーしました", "Copied", "已复制", "已複製", "복사됨";

    Scanning => "検索中", "Scanning", "正在搜索", "正在搜尋", "검색 중";
    Disconnected => "未接続", "Disconnected", "未连接", "未連線", "연결 안 됨";
    Connecting => "接続処理中", "Connecting…", "正在连接", "正在連線", "연결 중";
    Connected => "接続済み", "Connected", "已连接", "已連線", "연결됨";
    Reconnecting => "再接続待ち", "Waiting to reconnect", "等待重新连接", "等待重新連線", "재연결 대기 중";
    Monitor => "心拍計", "Heart rate monitor", "心率监测器", "心率監測器", "심박계";
    UnnamedMonitor => "BLE 心拍計 {}", "BLE heart rate monitor {}", "BLE 心率监测器 {}", "BLE 心率監測器 {}", "BLE 심박계 {}";
    UnnamedDevice => "Bluetooth 機器 {}", "Bluetooth device {}", "蓝牙设备 {}", "藍牙裝置 {}", "블루투스 기기 {}";
    ChooseDevice => "機器を選択", "Select device", "选择设备", "選擇裝置", "기기 선택";
    ChooseMonitor => "心拍計を選択", "Select a heart rate monitor", "选择心率监测器", "選擇心率監測器", "심박계 선택";
    ScanningMonitors => "心拍計を検索中", "Searching for heart rate monitors…", "正在搜索心率监测器…", "正在搜尋心率監測器…", "심박계 검색 중…";
    CheckBluetooth => "Bluetooth を確認してください", "Check your Bluetooth settings", "请检查蓝牙设置", "請檢查藍牙設定", "블루투스 설정을 확인하세요";
    ScanHint => "心拍計の電源を入れて再検索してください", "Turn on your heart rate monitor and scan again.", "请开启心率监测器，然后重新搜索。", "請開啟心率監測器，再搜尋一次。", "심박계를 켠 다음 다시 검색하세요.";
    OtherPaired => "その他のペアリング済み機器", "Other paired devices", "其他已配对的设备", "其他已配對的裝置", "페어링된 기타 기기";
    ScanAgain => "再検索", "Scan again", "重新搜索", "重新搜尋", "다시 검색";
    DisableAutoConnect => "自動接続を解除", "Turn off auto-connect", "关闭自动连接", "關閉自動連線", "자동 연결 끄기";
    AutoConnect => "登録した心拍計に自動接続", "Auto-connect to saved monitor", "自动连接已保存的心率监测器", "自動連線至已儲存的心率監測器", "저장된 심박계에 자동 연결";
    Connect => "接続", "Connect", "连接", "連線", "연결";
    Disconnect => "切断", "Disconnect", "断开连接", "中斷連線", "연결 해제";
    Stop => "停止", "Stop", "停止", "停止", "중지";
    SavedDevice => "登録済み", "Saved", "已保存", "已儲存", "저장됨";
    PairedDevice => "ペアリング済み", "Paired", "已配对", "已配對", "페어링됨";
    BatteryLevel => "電池残量 {}", "Battery level: {}", "电池电量：{}", "電池電量：{}", "배터리 잔량 {}";
    BatteryUnavailable => "電池残量を取得できません", "Battery level unavailable", "无法获取电池电量", "無法取得電池電量", "배터리 잔량을 확인할 수 없습니다";
    WindowsRequired => "Bluetooth 接続には Windows 10 または 11 が必要です", "Bluetooth connections require Windows 10 or 11", "蓝牙连接需要 Windows 10 或 11", "藍牙連線需要 Windows 10 或 11", "블루투스 연결에는 Windows 10 또는 11이 필요합니다";
    BluetoothTimeout => "Bluetooth 機器からの応答がタイムアウトしました", "The Bluetooth device took too long to respond", "蓝牙设备响应超时", "藍牙裝置回應逾時", "블루투스 기기가 제시간에 응답하지 않았습니다";
    BluetoothOff => "Bluetooth をオンにしてください", "Turn on Bluetooth", "请打开蓝牙", "請開啟藍牙", "블루투스를 켜세요";
    GattServiceAccess => "GATT サービスにアクセスできません（{}）", "Unable to access the GATT service ({})", "无法访问 GATT 服务（{}）", "無法存取 GATT 服務（{}）", "GATT 서비스에 액세스할 수 없습니다 ({})";
    GattCharacteristicAccess => "GATT 特性にアクセスできません（{}）", "Unable to access the GATT characteristic ({})", "无法访问 GATT 特征（{}）", "無法存取 GATT 特性（{}）", "GATT 특성에 액세스할 수 없습니다 ({})";
    GattServiceMissing => "対応する GATT サービスが見つかりません", "The required GATT service was not found", "未找到所需的 GATT 服务", "找不到所需的 GATT 服務", "필요한 GATT 서비스를 찾을 수 없습니다";
    GattCharacteristicMissing => "対応する GATT 特性が見つかりません", "The required GATT characteristic was not found", "未找到所需的 GATT 特征", "找不到所需的 GATT 特性", "필요한 GATT 특성을 찾을 수 없습니다";
    NotifyUnsupported => "この機器は心拍数の通知に対応していません", "This device does not support heart rate notifications", "此设备不支持心率通知", "此裝置不支援心率通知", "이 기기는 심박수 알림을 지원하지 않습니다";
    NotifyFailed => "心拍数の通知を開始できません（{}）", "Unable to start heart rate notifications ({})", "无法启用心率通知（{}）", "無法啟用心率通知（{}）", "심박수 알림을 시작할 수 없습니다 ({})";
    NotifyEnded => "心拍計の通知が終了しました", "Heart rate notifications ended", "心率通知已结束", "心率通知已結束", "심박수 알림이 종료되었습니다";
    NotifyInterrupted => "心拍計からの通知が途切れました", "No recent updates from the heart rate monitor", "一段时间未收到心率更新", "一段時間未收到心率更新", "심박계에서 한동안 새 데이터가 오지 않았습니다";
    MonitorLost => "心拍計との接続が切れました", "Connection to the heart rate monitor was lost", "与心率监测器的连接已断开", "與心率監測器的連線已中斷", "심박계 연결이 끊겼습니다";

    HeartRate => "心拍数", "Heart rate", "心率", "心率", "심박수";
    Measured => "実測", "Live", "实测", "實測", "실측";
    Estimating => "補完中", "Estimating", "正在估算", "正在估算", "추정 중";
    Estimated => "補完", "Estimated", "估算", "估算", "추정";
    WaitingForReading => "計測待ち", "Waiting for data", "等待读数", "等候讀數", "측정 대기 중";
    ChartStart => "60秒前", "60 s ago", "60 秒前", "60 秒前", "60초 전";
    ChartNow => "現在", "Now", "现在", "現在", "현재";
    Fallback => "切断時の補完", "When disconnected", "断开连接时", "連線中斷時", "연결이 끊겼을 때";
    EstimateFromHistory => "実測履歴から心拍数を補完", "Estimate heart rate from recent readings", "根据近期读数估算心率", "根據近期讀數估算心率", "최근 측정값으로 심박수 추정";
    History => "参照する履歴", "Reading history", "参考数据时长", "參考資料長度", "참조할 측정 기록";
    EstimateDuration => "補完を続ける時間", "Continue estimating for", "持续估算时长", "持續估算時間", "추정 유지 시간";
    UntilReconnect => "再接続するまで", "Until reconnected", "直到重新连接", "直到重新連線", "다시 연결될 때까지";
    MinuteSuffix => " 分", " min", " 分钟", " 分鐘", "분";

    WaitingToSend => "送信待ち", "Waiting to send", "等待发送", "等待傳送", "전송 대기 중";
    SendingPaused => "停止中", "Paused", "已暂停", "已暫停", "일시 중지됨";
    Sending => "送信中", "Sending", "正在发送", "正在傳送", "전송 중";
    SendError => "送信エラー", "Send error", "发送失败", "傳送失敗", "전송 오류";
    Destination => "送信先", "Destination", "目标地址", "目的地位址", "전송 주소";
    StopSending => "送信を停止", "Stop sending", "停止发送", "停止傳送", "전송 중지";
    StartSending => "送信を開始", "Start sending", "开始发送", "開始傳送", "전송 시작";
    EnableOsc => "OSC 送信を有効にする", "Enable OSC output", "启用 OSC 发送", "啟用 OSC 傳送", "OSC 전송 사용";
    OscFormat => "OSC フォーマット", "OSC format", "OSC 格式", "OSC 格式", "OSC 형식";
    OscFormatVrcosc => "VRCOSC 互換", "VRCOSC compatible", "VRCOSC 兼容", "VRCOSC 相容", "VRCOSC 호환";
    OscFormatHrOsc => "hr-osc 互換", "hr-osc compatible", "hr-osc 兼容", "hr-osc 相容", "hr-osc 호환";
    InvalidTarget => "IP アドレスとポートを入力してください（例 127.0.0.1:9000）", "Enter an IP address and port (e.g. 127.0.0.1:9000).", "请输入 IP 地址和端口，例如 127.0.0.1:9000。", "請輸入 IP 位址與連接埠，例如 127.0.0.1:9000。", "IP 주소와 포트를 입력하세요(예: 127.0.0.1:9000).";
    Custom => "カスタム", "Custom", "自定义", "自訂", "사용자 지정";
    CustomFormatTitle => "カスタム OSC フォーマット", "Custom OSC format", "自定义 OSC 格式", "自訂 OSC 格式", "사용자 지정 OSC 형식";
    CustomTarget => "設定画面の送信先：{}", "Destination from settings: {}", "设置中的目标地址：{}", "設定中的目的地位址：{}", "설정에 지정된 전송 주소: {}";
    CustomTargetInvalid => "設定画面の IP アドレスとポートを確認してください", "Check the IP address and port in Settings.", "请检查设置中的 IP 地址和端口。", "請檢查設定中的 IP 位址與連接埠。", "설정에서 IP 주소와 포트를 확인하세요.";
    OutgoingParameters => "送信パラメータ", "Output parameters", "输出参数", "輸出參數", "전송 매개변수";
    CustomHint => "ギミックの説明にあるパラメータ名・型・値を登録します。", "Enter the parameter names, types, and values specified by your avatar add-on.", "请根据头像组件的说明填写参数名称、类型和值。", "請依虛擬角色配件的說明填入參數名稱、型別和值。", "아바타 기믹 설명에 나오는 매개변수의 이름, 유형, 값을 입력하세요.";
    ParameterIndex => "パラメータ {}", "Parameter {}", "参数 {}", "參數 {}", "매개변수 {}";
    Remove => "削除", "Remove", "删除", "刪除", "삭제";
    ParameterName => "パラメータ名", "Parameter name", "参数名称", "參數名稱", "매개변수 이름";
    ParameterExample => "例：Heart/BPM", "e.g. Heart/BPM", "例如 Heart/BPM", "例如 Heart/BPM", "예: Heart/BPM";
    ParameterType => "型", "Type", "类型", "型別", "유형";
    ParameterValue => "値", "Value", "值", "值", "값";
    CurrentBpm => "現在の BPM", "Current BPM", "当前 BPM", "目前 BPM", "현재 BPM";
    AverageBpm => "平均 BPM", "Average BPM", "平均 BPM", "平均 BPM", "평균 BPM";
    UnitsDigit => "一の位", "Ones digit", "个位", "個位", "일의 자리";
    TensDigit => "十の位", "Tens digit", "十位", "十位", "십의 자리";
    HundredsDigit => "百の位", "Hundreds digit", "百位", "百位", "백의 자리";
    MapBpm => "BPM の範囲を変換", "Map BPM to a range", "映射 BPM 范围", "對應 BPM 範圍", "BPM 범위 변환";
    BpmActive => "BPM を送信中", "BPM is being sent", "正在发送 BPM", "正在傳送 BPM", "BPM 전송 중";
    BpmMeasured => "実測値を使用中", "Using live readings", "正在使用实测值", "正在使用實測值", "실측값 사용 중";
    BeatToggle => "拍ごとに反転", "Toggle on each beat", "每次心跳时切换", "每次心跳時切換", "박동마다 전환";
    FixedValue => "固定値", "Fixed value", "固定值", "固定值", "고정값";
    InputBpm => "入力 BPM", "Input BPM", "输入 BPM", "輸入 BPM", "입력 BPM";
    OutputValue => "出力値", "Output value", "输出值", "輸出值", "출력값";
    LowerBound => "下限", "Min", "下限", "下限", "최솟값";
    UpperBound => "上限", "Max", "上限", "上限", "최댓값";
    RoundInt => "Int は最も近い整数に丸めます。", "Int values are rounded to the nearest integer.", "Int 值会四舍五入为最接近的整数。", "Int 值會四捨五入至最接近的整數。", "Int 값은 가장 가까운 정수로 반올림합니다.";
    WhenStopped => "送信停止時", "When sending stops", "停止发送时", "停止傳送時", "전송 중지 시";
    ResetValue => "0 / false に戻す", "Reset to 0 / false", "重置为 0 / false", "重設為 0 / false", "0 / false로 초기화";
    SendFixed => "固定値を送る", "Send a fixed value", "发送固定值", "傳送固定值", "고정값 전송";
    KeepLast => "最後の値を保持（送信しない）", "Keep the last value without sending", "保留最后一个值（不发送）", "保留最後一個值（不傳送）", "마지막 값 유지(전송 안 함)";
    AddParameter => "＋ パラメータを追加", "+ Add parameter", "＋ 添加参数", "＋ 新增參數", "+ 매개변수 추가";
    Preview => "プレビュー", "Preview", "预览", "預覽", "미리 보기";
    Stopped => "停止", "Stopped", "已停止", "已停止", "중지됨";
    Average => "平均", "Average", "平均", "平均", "평균";
    BeatOn => "拍フラグをオン", "Beat on", "心跳标记开启", "心跳旗標開啟", "박동 플래그 켜기";
    NoSend => "送信なし", "Not sent", "不发送", "不傳送", "전송 안 함";
    PreviewOnly => "プレビューでは OSC を送信しません。", "Previewing does not send OSC messages.", "预览时不会发送 OSC 消息。", "預覽時不會傳送 OSC 訊息。", "미리 보기에서는 OSC 메시지가 전송되지 않습니다.";
    TestHint => "テストするには、メイン画面で OSC 送信を停止してから、この画面を開き直してください。", "To run a test, stop OSC output on the main screen and reopen this editor.", "如需测试，请先在主界面停止 OSC 发送，再重新打开此编辑器。", "若要測試，請先在主畫面停止 OSC 傳送，再重新開啟此編輯器。", "테스트하려면 메인 화면에서 OSC 전송을 중지한 뒤 이 편집기를 다시 여세요.";
    TestSend => "テスト送信", "Send test", "发送测试消息", "傳送測試訊息", "테스트 전송";
    TestNoParameters => "送信停止時に送るパラメータがありません。", "No parameters are configured to send when output stops.", "未设置停止发送时要发送的参数。", "未設定停止傳送時要傳送的參數。", "전송 중지 시 보낼 매개변수가 없습니다.";
    TestSent => "送信しました。VRChat の OSC Debug で受信を確認してください。", "Test sent. Check OSC Debug in VRChat to confirm receipt.", "已发送测试消息。请在 VRChat 的 OSC Debug 中确认是否收到。", "已傳送測試訊息。請在 VRChat 的 OSC Debug 中確認是否收到。", "테스트 메시지를 보냈습니다. VRChat의 OSC Debug에서 수신 여부를 확인하세요.";
    TestFailed => "テスト送信に失敗しました。", "Could not send the test message.", "未能发送测试消息。", "無法傳送測試訊息。", "테스트 메시지를 보내지 못했습니다.";
    TestUnavailable => "送信サービスに接続できませんでした。", "Could not connect to the OSC service.", "无法连接到 OSC 服务。", "無法連線至 OSC 服務。", "OSC 서비스에 연결할 수 없습니다.";
    StopLiveOutput => "通常の OSC 送信を停止してください。", "Stop regular OSC output before sending a test.", "请先停止常规 OSC 发送，再发送测试消息。", "請先停止一般 OSC 傳送，再傳送測試訊息。", "테스트 메시지를 보내기 전에 일반 OSC 전송을 중지하세요.";
    NameRequired => "パラメータ名を入力してください。", "Enter a parameter name.", "请输入参数名称。", "請輸入參數名稱。", "매개변수 이름을 입력하세요.";
    NameInvalid => "半角英数字・記号で 72 文字以内にしてください。空白、ワイルドカード、空の階層は使えません。", "Use up to 72 ASCII characters. Spaces, wildcards, and empty path segments are invalid.", "最多可输入 72 个 ASCII 字符。不能使用空格、通配符或空路径段。", "最多可輸入 72 個 ASCII 字元。不可使用空格、萬用字元或空白路徑區段。", "ASCII 문자 72자 이내로 입력하세요. 공백, 와일드카드, 빈 경로 구간은 사용할 수 없습니다.";
    InputTypeMismatch => "型に合う送信値を選択してください。", "Choose a value that matches the parameter type.", "请选择与参数类型匹配的值。", "請選擇符合參數型別的值。", "매개변수 유형에 맞는 값을 선택하세요.";
    InvalidRange => "入力 BPM は 0～65535 の範囲で下限を上限より小さくし、出力値は型の範囲内にしてください。", "Set the input BPM limits between 0 and 65535, with Min below Max. Output values must fit the parameter type.", "输入 BPM 的上下限须在 0 至 65535 之间，且下限须小于上限。输出值须在参数类型允许的范围内。", "輸入 BPM 的上下限須介於 0 至 65535 之間，且下限須小於上限。輸出值須在參數型別允許的範圍內。", "입력 BPM의 최솟값과 최댓값은 0~65535 범위여야 하며 최솟값은 최댓값보다 작아야 합니다. 출력값은 매개변수 유형의 범위 안에 있어야 합니다.";
    InvalidFixedValue => "固定値が型の範囲外です。", "The fixed value is outside the range for this type.", "固定值超出此类型允许的范围。", "固定值超出此型別允許的範圍。", "고정값이 이 유형의 범위를 벗어났습니다.";
    DuplicateAddress => "同じ OSC アドレスが既にあります。", "This OSC address is already in use.", "此 OSC 地址已存在。", "此 OSC 位址已存在。", "이미 사용 중인 OSC 주소입니다.";
    NoParameters => "パラメータを 1 件以上追加してください。", "Add at least one parameter.", "请至少添加一个参数。", "請至少新增一個參數。", "매개변수를 하나 이상 추가하세요.";
    TooManyParameters => "パラメータは最大 {} 件です。", "You can add up to {} parameters.", "最多可添加 {} 个参数。", "最多可新增 {} 個參數。", "매개변수는 최대 {}개까지 추가할 수 있습니다.";
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_display_languages_and_chinese_scripts() {
        for (tag, expected) in [
            ("ja-JP", Language::Japanese),
            ("en-GB", Language::English),
            ("ko-KR", Language::Korean),
            ("zh-CN", Language::SimplifiedChinese),
            ("zh-Hans-SG", Language::SimplifiedChinese),
            ("zh-Hans-TW", Language::SimplifiedChinese),
            ("zh-TW", Language::TraditionalChinese),
            ("zh-HK", Language::TraditionalChinese),
            ("zh-MO", Language::TraditionalChinese),
            ("zh-Hant-CN", Language::TraditionalChinese),
            ("zh_TW.UTF-8", Language::TraditionalChinese),
            ("fr-FR", Language::English),
        ] {
            assert_eq!(Language::from_tag(tag), expected, "{tag}");
            assert_eq!(Language::System.resolve(expected), expected);
            assert_eq!(Language::Korean.resolve(expected), Language::Korean);
        }
    }

    #[test]
    fn every_translation_keeps_the_expected_placeholder() {
        for &key in ALL_TEXT {
            let english = Language::English.text(key);
            for language in Language::CHOICES
                .into_iter()
                .filter(|&l| l != Language::System)
            {
                let text = language.text(key);
                assert!(!text.trim().is_empty(), "{english} ({language:?})");
                assert_eq!(
                    text.matches("{}").count(),
                    english.matches("{}").count(),
                    "{english} ({language:?})"
                );
            }
        }
    }
}
