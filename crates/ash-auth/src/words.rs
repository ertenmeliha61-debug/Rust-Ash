//! Names and descriptions for people.

use crate::actions;
use crate::options::Options;
use ash::Labels;
use ash::describe::{ActionDescription, Feature, FeatureKind, Place, Said};
use ash::resource::Action;

pub(crate) fn labels(ko: &str, ja: &str, en: &str, zh_tw: &str, zh_cn: &str) -> Labels {
    Labels::new([("ko", ko), ("ja", ja), ("en", en), ("zh-TW", zh_tw), ("zh-CN", zh_cn)])
}

pub(crate) fn register() -> Labels {
    labels(
        "비밀번호로 가입",
        "パスワードで登録",
        "Register with a password",
        "以密碼註冊",
        "使用密码注册",
    )
}
pub(crate) fn sign_in() -> Labels {
    labels(
        "비밀번호로 로그인",
        "パスワードでログイン",
        "Sign in with a password",
        "以密碼登入",
        "使用密码登录",
    )
}
pub(crate) fn change() -> Labels {
    labels("비밀번호 변경", "パスワードを変更", "Change password", "變更密碼", "修改密码")
}
pub(crate) fn forgot() -> Labels {
    labels(
        "비밀번호 재설정 메일 요청",
        "パスワード再設定メールを依頼",
        "Request a password reset",
        "申請重設密碼郵件",
        "申请重置密码邮件",
    )
}
pub(crate) fn reset() -> Labels {
    labels("비밀번호 재설정", "パスワードを再設定", "Reset password", "重設密碼", "重置密码")
}
pub(crate) fn store_hash() -> Labels {
    labels(
        "비밀번호 해시 저장",
        "パスワードのハッシュを保存",
        "Store a password hash",
        "儲存密碼雜湊值",
        "保存密码哈希值",
    )
}
pub(crate) fn register_other() -> Labels {
    labels(
        "외부 계정으로 가입",
        "外部アカウントで登録",
        "Register with another service",
        "以第三方帳號註冊",
        "使用第三方账号注册",
    )
}
pub(crate) fn sign_in_with(service: &str) -> Labels {
    labels(
        &format!("{service} 계정으로 로그인"),
        &format!("{service} でログイン"),
        &format!("Sign in with {service}"),
        &format!("使用 {service} 登入"),
        &format!("使用 {service} 登录"),
    )
}
pub(crate) fn password() -> Labels {
    labels("비밀번호", "パスワード", "Password", "密碼", "密码")
}
pub(crate) fn current_password() -> Labels {
    labels("현재 비밀번호", "現在のパスワード", "Current password", "目前密碼", "当前密码")
}
pub(crate) fn token() -> Labels {
    labels(
        "메일로 받은 토큰",
        "メールのトークン",
        "Token of the mail",
        "郵件中的權杖",
        "邮件中的令牌",
    )
}
pub(crate) fn hash() -> Labels {
    labels("비밀번호 해시", "パスワードのハッシュ", "Password hash", "密碼雜湊值", "密码哈希值")
}
pub(crate) fn confirmed() -> Labels {
    labels("확인된 주소", "確認済みのアドレス", "Confirmed address", "已驗證的地址", "已验证的地址")
}
pub(crate) fn subject() -> Labels {
    labels(
        "서비스의 사용자 ID",
        "サービス側のユーザー ID",
        "User ID at the service",
        "服務的使用者 ID",
        "服务的用户 ID",
    )
}
pub(crate) fn address() -> Labels {
    labels("이메일", "メールアドレス", "E-mail address", "電子郵件", "电子邮件")
}
pub(crate) fn verified() -> Labels {
    labels(
        "이메일 확인 여부",
        "メールアドレスの確認状況",
        "Address is verified",
        "電子郵件是否已驗證",
        "电子邮件是否已验证",
    )
}
pub(crate) fn fields() -> Labels {
    labels("그 밖의 정보", "その他の情報", "Other details", "其他資料", "其他信息")
}

/// What an action of this crate does.
pub(crate) fn describe(options: &Options, action: &Action) -> ActionDescription {
    let all = ActionDescription::default();
    let tries = options.password.as_ref().map_or(0, |password| password.tries);
    match action.name.as_str() {
        actions::REGISTER => all.feature(a_few_accounts()).feature(hashes(options)),
        actions::SIGN_IN => all.feature(a_few_tries(tries)).feature(checks_password()),
        actions::CHANGE => all
            .feature(a_few_tries(tries))
            .feature(checks_current_password())
            .feature(hashes(options))
            .feature(ends_others()),
        actions::STORE_HASH => all.feature(only_inside()),
        actions::FORGOT => all.feature(a_few_mails()).feature(sends_token()),
        actions::RESET => all.feature(checks_token()).feature(hashes(options)).feature(ends_all()),
        actions::REGISTER_OTHER => all.feature(only_inside()),
        name => match options.providers.iter().find(|p| p.action().as_str() == name) {
            Some(provider) => all.feature(signs_in_with(&provider.title)),
            None => all,
        },
    }
}

fn limit(title: Said) -> Feature {
    let feature = Feature::new(Place::First, FeatureKind::Limit, title);
    feature.refuses(429, "too_many_requests", "too many requests, try again later")
}
fn a_few_tries(tries: u64) -> Feature {
    let title = Said::new(
        "계정과 IP 주소마다 15분에 {tries}번까지",
        "アカウントと IP アドレスごとに 15 分間で {tries} 回まで",
        "At most {tries} tries in 15 minutes for each account and IP address",
        "每個帳號與 IP 位址在 15 分鐘內最多嘗試 {tries} 次",
        "每个账号和 IP 地址在 15 分钟内最多尝试 {tries} 次",
    );
    limit(title.with("tries", tries.to_string()))
}
fn a_few_accounts() -> Feature {
    limit(Said::new(
        "IP 주소마다 1시간에 30번까지",
        "IP アドレスごとに 1 時間に 30 回まで",
        "At most 30 per hour for each IP address",
        "每個 IP 位址每小時最多 30 次",
        "每个 IP 地址每小时最多 30 次",
    ))
}
fn a_few_mails() -> Feature {
    limit(Said::new(
        "계정마다 1시간에 5번, IP 주소마다 30번까지",
        "1 時間にアカウントごとに 5 回、IP アドレスごとに 30 回まで",
        "At most 5 per hour for each account, and 30 for each IP address",
        "每小時每個帳號最多 5 次，每個 IP 位址最多 30 次",
        "每小时每个账号最多 5 次，每个 IP 地址最多 30 次",
    ))
}

fn identity(place: Place, title: Said) -> Feature {
    Feature::new(place, FeatureKind::Identity, title)
}
fn checks_password() -> Feature {
    identity(
        Place::Run,
        Said::new("비밀번호 확인", "パスワードを確認", "Checks the password", "驗證密碼", "验证密码"),
    )
    .note(Said::new(
        "가입하지 않은 주소도 걸리는 시간과 오류가 같아서, 가입 여부를 알 수 없습니다",
        "未登録のアドレスでも所要時間とエラーは同じなので、登録の有無は分かりません",
        "An unknown address takes as long and gets the same error, so nobody can find out who has an account",
        "未註冊的地址也會花費相同時間並得到相同錯誤，因此無法得知是否已註冊",
        "未注册的地址耗时和错误都相同，因此无法得知是否已注册",
    ))
    .refuses(422, "invalid", "the address or the password is wrong")
}
fn checks_current_password() -> Feature {
    identity(
        Place::Before,
        Said::new(
            "현재 비밀번호 확인",
            "現在のパスワードを確認",
            "Checks the current password",
            "驗證目前密碼",
            "验证当前密码",
        ),
    )
    .refuses(422, "invalid", "is wrong")
}
fn hashes(options: &Options) -> Feature {
    let cost = options.password.as_ref().map(|password| password.cost);
    let feature = identity(
        Place::Before,
        Said::new(
            "비밀번호는 해시로만 저장",
            "パスワードはハッシュだけを保存",
            "Only stores a hash of the password",
            "僅儲存密碼的雜湊值",
            "仅保存密码的哈希值",
        ),
    );
    match cost {
        Some(cost) => feature.code(format!("Argon2id, m={}, t={}, p=1", cost.memory, cost.passes)),
        None => feature,
    }
}
fn ends_others() -> Feature {
    identity(
        Place::Committed,
        Said::new(
            "다른 기기는 모두 로그아웃",
            "ほかの端末はすべてログアウト",
            "Signs out all other devices",
            "登出其他所有裝置",
            "退出其他所有设备",
        ),
    )
}
fn ends_all() -> Feature {
    identity(
        Place::Run,
        Said::new(
            "모든 기기에서 로그아웃",
            "すべての端末からログアウト",
            "Signs out all devices",
            "登出所有裝置",
            "退出所有设备",
        ),
    )
}
fn sends_token() -> Feature {
    let title = Said::new(
        "1시간 동안 한 번만 쓸 수 있는 토큰을 메일로 보냄",
        "1 時間以内に 1 回だけ使えるトークンをメールで送る",
        "Mails a token that works once, for one hour",
        "寄送一小時內有效且只能使用一次的權杖",
        "发送一小时内有效且只能使用一次的令牌",
    );
    Feature::new(Place::Run, FeatureKind::Mail, title).note(Said::new(
        "가입하지 않은 주소여도 응답은 같습니다",
        "未登録のアドレスでも応答は同じです",
        "The answer is the same for unknown addresses",
        "未註冊的地址也會得到相同回應",
        "未注册的地址也会得到相同响应",
    ))
}
fn checks_token() -> Feature {
    identity(
        Place::Run,
        Said::new(
            "메일로 받은 토큰 확인",
            "メールのトークンを確認",
            "Checks the token of the mail",
            "驗證郵件中的權杖",
            "验证邮件中的令牌",
        ),
    )
    .refuses(422, "invalid", "is not valid any more, ask for a new one")
}
fn signs_in_with(service: &str) -> Feature {
    let title = Said::new(
        "{service} 계정으로 로그인",
        "{service} でログイン",
        "Signs in with {service}",
        "使用 {service} 登入",
        "使用 {service} 登录",
    );
    let feature = identity(Place::Run, title.with("service", service));
    let feature = feature.case(
        Said::new(
            "처음 보는 계정이고 이메일이 확인되었으면",
            "初めてのアカウントで、メールアドレスが確認済みの場合",
            "When the account is new here and its e-mail address is verified",
            "首次使用此帳號且電子郵件已驗證時",
            "首次使用该账号且电子邮件已验证时",
        ),
        Said::new(
            "이메일이 같은 사용자와 연결하고, 없으면 새로 만듭니다",
            "同じメールアドレスのユーザーと連携し、いなければ新しく作成します",
            "It is linked to the user with this address, or to a new one",
            "連結至相同電子郵件的使用者，若無則建立新使用者",
            "关联到相同电子邮件的用户，若没有则新建用户",
        ),
    );
    feature.case(
        Said::new(
            "이메일이 확인되지 않았으면",
            "メールアドレスが未確認の場合",
            "When the address is not verified",
            "電子郵件未驗證時",
            "电子邮件未验证时",
        ),
        Said::new("거절합니다", "断ります", "It is refused", "拒絕", "拒绝"),
    )
}
fn only_inside() -> Feature {
    identity(
        Place::Logic,
        Said::new(
            "로그인 기능 안에서만 사용",
            "ログイン機能の内部でのみ使用",
            "Only used by the sign-in itself",
            "僅供登入功能內部使用",
            "仅供登录功能内部使用",
        ),
    )
}
