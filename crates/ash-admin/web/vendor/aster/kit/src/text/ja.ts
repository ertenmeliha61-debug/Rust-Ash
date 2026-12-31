// 日本語。
import { type KitMessageKey } from './en';

export const ja: Record<KitMessageKey, string> = {
  'common.loading': '読み込み中…',
  'common.close': '閉じる',
  'common.confirm': '確認',
  'common.cancel': 'キャンセル',
  'common.language': '言語',

  'confirm.type': '確認のため {text} と入力してください',

  'error.unknown': 'エラー',
  'error.canceled': 'キャンセルされました',
  'error.invalid_argument': '入力が無効です',
  'error.deadline_exceeded': 'タイムアウトしました',
  'error.not_found': '見つかりません',
  'error.already_exists': 'すでに存在します',
  'error.permission_denied': '権限がありません',
  'error.resource_exhausted': 'クォータを超えています',
  'error.failed_precondition': '現在は実行できません',
  'error.aborted': '途中で変更されました',
  'error.out_of_range': '範囲外です',
  'error.unimplemented': 'サポートされていません',
  'error.internal': '内部エラー',
  'error.unavailable': '利用できません',
  'error.data_loss': 'データ損失',
  'error.unauthenticated': 'サインインしていません',

  'shell.search': '検索',
  'shell.searchPlaceholder': 'ページや操作を検索…',
  'shell.commandMenu': 'コマンドメニュー',
  'shell.noResults': '一致するものはありません。',
  'shell.goTo': '移動先',
  'shell.actions': '操作',
  'shell.navigate': '移動',
  'shell.open': '開く',
  'shell.theme': 'テーマ',
  'shell.themeDark': 'ダークテーマ',
  'shell.themeLight': 'ライトテーマ',
  'shell.themeSystem': 'システムに合わせる',
  'shell.collapseSidebar': 'サイドバーを折りたたむ',
  'shell.expandSidebar': 'サイドバーを展開',
  'shell.openNav': 'メニューを開く',
  'shell.closeNav': 'メニューを閉じる',

  'nav.label': 'メインナビゲーション',
  'nav.show': '{name} を表示',
  'nav.hide': '{name} を非表示',

  'login.signOut': 'サインアウト',

  'page.notFound': 'ページが見つかりません',
  'page.backHome': 'ホームに戻る',
  'page.forbidden': '利用できません',
  'page.forbiddenText': 'あなたのロールにはこのページの権限がありません。',
};
