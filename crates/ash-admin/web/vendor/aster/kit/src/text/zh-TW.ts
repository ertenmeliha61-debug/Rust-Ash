// 繁體中文（台灣）。
import { type KitMessageKey } from './en';

export const zhTW: Record<KitMessageKey, string> = {
  'common.loading': '載入中…',
  'common.close': '關閉',
  'common.confirm': '確認',
  'common.cancel': '取消',
  'common.language': '語言',

  'confirm.type': '請輸入 {text} 以確認',

  'error.unknown': '錯誤',
  'error.canceled': '已取消',
  'error.invalid_argument': '輸入有誤',
  'error.deadline_exceeded': '逾時',
  'error.not_found': '找不到',
  'error.already_exists': '已經存在',
  'error.permission_denied': '沒有權限',
  'error.resource_exhausted': '超出配額',
  'error.failed_precondition': '目前無法執行',
  'error.aborted': '資料已被變更',
  'error.out_of_range': '超出範圍',
  'error.unimplemented': '不支援',
  'error.internal': '內部錯誤',
  'error.unavailable': '無法連線',
  'error.data_loss': '資料遺失',
  'error.unauthenticated': '尚未登入',

  'shell.search': '搜尋',
  'shell.searchPlaceholder': '搜尋頁面和操作…',
  'shell.commandMenu': '指令選單',
  'shell.noResults': '找不到符合的項目。',
  'shell.goTo': '前往',
  'shell.actions': '動作',
  'shell.navigate': '移動',
  'shell.open': '開啟',
  'shell.theme': '主題',
  'shell.themeDark': '深色主題',
  'shell.themeLight': '淺色主題',
  'shell.themeSystem': '跟隨系統',
  'shell.collapseSidebar': '收合側邊欄',
  'shell.expandSidebar': '展開側邊欄',
  'shell.openNav': '開啟選單',
  'shell.closeNav': '關閉選單',

  'nav.label': '主要導覽',
  'nav.show': '展開 {name}',
  'nav.hide': '收合 {name}',

  'login.signOut': '登出',

  'page.notFound': '找不到頁面',
  'page.backHome': '回到首頁',
  'page.forbidden': '無法使用',
  'page.forbiddenText': '您的角色沒有這個頁面的權限。',
};
