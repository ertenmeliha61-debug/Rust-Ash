// 简体中文。
import { type KitMessageKey } from './en';

export const zhCN: Record<KitMessageKey, string> = {
  'common.loading': '加载中…',
  'common.close': '关闭',
  'common.confirm': '确认',
  'common.cancel': '取消',
  'common.language': '语言',

  'confirm.type': '请输入 {text} 以确认',

  'error.unknown': '错误',
  'error.canceled': '已取消',
  'error.invalid_argument': '输入有误',
  'error.deadline_exceeded': '超时',
  'error.not_found': '未找到',
  'error.already_exists': '已存在',
  'error.permission_denied': '无权限',
  'error.resource_exhausted': '超出配额',
  'error.failed_precondition': '当前无法执行',
  'error.aborted': '数据已被更改',
  'error.out_of_range': '超出范围',
  'error.unimplemented': '不支持',
  'error.internal': '内部错误',
  'error.unavailable': '服务不可用',
  'error.data_loss': '数据丢失',
  'error.unauthenticated': '未登录',

  'shell.search': '搜索',
  'shell.searchPlaceholder': '搜索页面和操作…',
  'shell.commandMenu': '命令菜单',
  'shell.noResults': '没有匹配的结果。',
  'shell.goTo': '前往',
  'shell.actions': '操作',
  'shell.navigate': '移动',
  'shell.open': '打开',
  'shell.theme': '主题',
  'shell.themeDark': '深色主题',
  'shell.themeLight': '浅色主题',
  'shell.themeSystem': '跟随系统',
  'shell.collapseSidebar': '收起侧边栏',
  'shell.expandSidebar': '展开侧边栏',
  'shell.openNav': '打开菜单',
  'shell.closeNav': '关闭菜单',

  'nav.label': '主导航',
  'nav.show': '展开 {name}',
  'nav.hide': '收起 {name}',

  'login.signOut': '退出登录',

  'page.notFound': '页面不存在',
  'page.backHome': '返回首页',
  'page.forbidden': '无法访问',
  'page.forbiddenText': '您的角色没有此页面的权限。',
};
