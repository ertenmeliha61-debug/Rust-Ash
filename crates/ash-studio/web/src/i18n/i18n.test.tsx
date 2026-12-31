import { cleanup, fireEvent, render, renderHook, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, test, vi } from 'vitest'
import type { Text } from '../blueprint.ts'
import { en, type Language } from './en.ts'
import { fill, sentence } from './fill.ts'
import { LANGUAGE_NAMES, languageFor, LanguageProvider, useWords, type LanguageId } from './index.tsx'
import { ja } from './ja.ts'
import { ko } from './ko.ts'
import { zhCN } from './zh-CN.ts'
import { zhTW } from './zh-TW.ts'

const others: [LanguageId, Language][] = [['ko', ko], ['ja', ja], ['zh-TW', zhTW], ['zh-CN', zhCN]]
const placesOf = (text: string) => [...text.matchAll(/\{\w+\}/g)].map(([place]) => place).sort()

describe.each(others)('%s', (_, language) => {
  it('fills in the same as in English', () => {
    for (const part of ['ui', 'phrases'] as const) {
      const [own, english] = [language[part], en[part]] as Record<string, string>[]
      const wrong = Object.keys(english!).filter((key) => String(placesOf(own![key]!)) !== String(placesOf(english![key]!)))
      expect(wrong).toEqual([])
    }
  })
  it('has no English sentences left', () => {
    const texts = Object.values({ ...language.ui, ...language.phrases }).filter((text) => text.replace(PLACES, '').trim())
    // Names, code and signs are the same everywhere.
    expect(texts.filter((text) => !/[^\u0000-\u007f\u00b7]/.test(text)).filter((text) => text !== 'Hook')).toEqual([])
  })
})
const PLACES = /\{\w+\}|[·(),~]/g

const claim: Text = { phrase: 'equals', text: 'status is :paid', values: { name: 'status', value: ':paid' } }
const check: Text = { phrase: 'check', text: 'Check that status is :paid', values: { claim } }
const say = (language: Language, text: Text) => sentence(language, text).map((piece) => (typeof piece === 'string' ? piece : piece.it)).join('')

test('sentences are made of others in the order of each language', () => {
  expect(say(en, check)).toBe('Check that status is :paid')
  expect(say(ko, check)).toBe('status 값이 :paid인지 확인')
  expect(say(ja, check)).toBe('status が :paid であることを確認')
  expect(say(zhTW, check)).toBe('確認 status 是 :paid')
  expect(say(zhCN, check)).toBe('确认 status 是 :paid')
  const when = (language: Language) => fill<string>(language, language.ui.only_when, { condition: claim }).map((piece) => (typeof piece === 'string' ? piece : piece.it)).join('')
  expect(when(ko)).toBe('status 값이 :paid인 경우에만 실행')
  expect(when(ja)).toBe('status が :paid である場合のみ実行')
  expect(when(zhTW)).toBe('只在 status 是 :paid 時執行')
})

test('extensions bring their own sentences', () => {
  const time: Text = { texts: { ko: '{number}분', en: '{number} minutes', 'zh-TW': '{number} 分鐘' }, text: '5 minutes', values: { number: '5' } }
  const cache: Text = {
    texts: { ko: '{name} 결과를 {time} 동안 보관', en: 'Keep {name} for {time}', 'zh-TW': '保留 {name} 的結果 {time}', 'zh-CN': '' },
    text: 'Keep search for 5 minutes',
    values: { name: 'search', time },
  }
  expect(say(en, cache)).toBe('Keep search for 5 minutes')
  expect(say(ko, cache)).toBe('search 결과를 5분 동안 보관')
  expect(say(zhTW, cache)).toBe('保留 search 的結果 5 分鐘')
  // Only names look like code.
  expect(sentence(ko, cache)).toEqual([{ it: 'search' }, ' 결과를 5분 동안 보관'])
  // In a language that the extension does not have
  expect(say(ja, cache)).toBe('Keep search for 5 minutes')
  expect(say(ja, { texts: {}, text: 'Wait', values: {} })).toBe('Wait')
  // Inside of a sentence of the page, and with Chinese on both sides of it
  const often: Text = { texts: { 'zh-TW': '很常' }, text: 'often', values: {} }
  expect(fill<string>(zhTW, zhTW.ui.only_when, { condition: often })).toEqual(['只在很常時執行'])
})

test('several names are joined like in each language', () => {
  const load: Text = { phrase: 'load', text: '', values: { names: { all: ['a', 'b', 'c'] } } }
  expect([en, ko, ja, zhTW].map((language) => say(language, load))).toEqual(['Load a, b and c', 'a, b, c 불러오기', 'a、b、c を読み込み', '載入 a、b 和 c'])
})

test('Chinese and Japanese have no spaces between their own characters', () => {
  const worked: Text = { phrase: 'has_worked', text: '', values: {} }
  const when = fill<string>(zhTW, zhTW.ui.only_when, { condition: worked })
  expect(when).toEqual(['只在前面全部成功時執行'])
})

test('a name for people is only shown when it says more than the one in the code', () => {
  const name = (name: string, label: string) => {
    const { result } = renderHook(useWords)
    return result.current.called(name, { en: label, ko: '주문' })
  }
  expect(name('place', 'Place an order')).toBe('Place an order')
  expect([name('read', 'Read'), name('OrderItem', 'Order item'), name('put_back', 'Put back')]).toEqual([undefined, undefined, undefined])
  expect(name('id', '')).toBeUndefined()
})

test('what the page does not know is shown in English', () => {
  expect(say(ko, { phrase: 'from_the_future', text: 'Fly to Mars', values: {} })).toBe('Fly to Mars')
  expect(say(ko, '주문을 보냅니다')).toBe('주문을 보냅니다')
})

test('the browser says which language comes first', () => {
  expect(languageFor(['fr-FR', 'ja-JP', 'en'])).toBe('ja')
  expect(languageFor(['zh-Hant-TW'])).toBe('zh-TW')
  expect(languageFor(['zh-HK'])).toBe('zh-TW')
  expect(languageFor(['zh'])).toBe('zh-CN')
  expect(languageFor(['zh-SG', 'zh-TW'])).toBe('zh-CN')
  expect(languageFor(['fr'])).toBe('en')
})

describe('the choice', () => {
  beforeEach(() => localStorage.clear())
  afterEach(() => {
    cleanup()
    vi.restoreAllMocks()
  })
  function Page() {
    const { t, choose } = useWords()
    return (Object.keys(LANGUAGE_NAMES) as LanguageId[]).map((id) => (
      <button key={id} onClick={() => choose(id)}>
        {id} {t('map')}
      </button>
    ))
  }
  it('is kept, and tells the browser', () => {
    vi.spyOn(navigator, 'languages', 'get').mockReturnValue(['ko-KR'])
    const { unmount } = render(<Page />, { wrapper: LanguageProvider })
    expect(document.documentElement.lang).toBe('ko')
    fireEvent.click(screen.getByText('zh-TW 맵'))
    expect(document.documentElement.lang).toBe('zh-TW')
    unmount()
    render(<Page />, { wrapper: LanguageProvider })
    expect(screen.getByText('zh-TW 地圖')).toBeTruthy()
  })
})
