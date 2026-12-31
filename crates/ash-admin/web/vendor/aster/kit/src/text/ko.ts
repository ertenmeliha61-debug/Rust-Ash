// 한국어.
import { type KitMessageKey } from './en';

export const ko: Record<KitMessageKey, string> = {
  'common.loading': '불러오는 중…',
  'common.close': '닫기',
  'common.confirm': '확인',
  'common.cancel': '취소',
  'common.language': '언어',

  'confirm.type': '확인하려면 {text}을(를) 입력하세요',

  'error.unknown': '오류',
  'error.canceled': '취소됨',
  'error.invalid_argument': '잘못된 입력',
  'error.deadline_exceeded': '시간 초과',
  'error.not_found': '찾을 수 없음',
  'error.already_exists': '이미 있음',
  'error.permission_denied': '권한 없음',
  'error.resource_exhausted': '할당량 초과',
  'error.failed_precondition': '지금은 할 수 없음',
  'error.aborted': '그 사이에 변경됨',
  'error.out_of_range': '범위 초과',
  'error.unimplemented': '지원하지 않음',
  'error.internal': '내부 오류',
  'error.unavailable': '연결할 수 없음',
  'error.data_loss': '데이터 손실',
  'error.unauthenticated': '로그인 필요',

  'shell.search': '검색',
  'shell.searchPlaceholder': '페이지와 작업 검색…',
  'shell.commandMenu': '명령 메뉴',
  'shell.noResults': '일치하는 항목이 없습니다.',
  'shell.goTo': '이동',
  'shell.actions': '작업',
  'shell.navigate': '이동',
  'shell.open': '열기',
  'shell.theme': '테마',
  'shell.themeDark': '어두운 테마',
  'shell.themeLight': '밝은 테마',
  'shell.themeSystem': '시스템 설정 따르기',
  'shell.collapseSidebar': '사이드바 접기',
  'shell.expandSidebar': '사이드바 펼치기',
  'shell.openNav': '메뉴 열기',
  'shell.closeNav': '메뉴 닫기',

  'nav.label': '주 메뉴',
  'nav.show': '{name} 펼치기',
  'nav.hide': '{name} 접기',

  'login.signOut': '로그아웃',

  'page.notFound': '페이지를 찾을 수 없습니다',
  'page.backHome': '홈으로 돌아가기',
  'page.forbidden': '열 수 없는 페이지',
  'page.forbiddenText': '현재 역할에는 이 페이지 권한이 없습니다.',
};
