import { screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it } from 'vitest'
import { matchup, NYK } from '../test/fixtures'
import { mockApi, renderAt } from '../test/render'

const text = (el: HTMLElement | null) => el?.textContent ?? ''

async function open() {
  mockApi({ '/api/games/401': matchup })
  renderAt('/games/401')
  await screen.findByRole('heading', { name: 'NYK @ BOS' })
}

describe('Matchup', () => {
  it('groups projections by team, away first', async () => {
    await open()
    const sections = screen.getAllByRole('region', { name: /projections$/ })
    expect(sections.map((s) => s.getAttribute('aria-label'))).toEqual([
      'New York Knicks projections',
      'Boston Celtics projections',
    ])
    const rowTexts = (el: HTMLElement) =>
      within(el)
        .getAllByRole('button', { name: /proj/i })
        .map((b) => text(b.closest('li')))
    const nyk = rowTexts(sections[0])
    expect(nyk).toHaveLength(1)
    expect(nyk[0]).toContain('Jalen Brunson')
    const bos = rowTexts(sections[1])
    expect(bos).toHaveLength(3)
    expect(bos[0]).toContain('Jayson Tatum')
    expect(bos[1]).toContain('Derrick White')
    expect(bos[2]).toContain('Sam Hauser')
    expect(within(sections[1]).getByRole('heading', { level: 2 }).textContent).toBe('BOS projections')
    const tatum = within(sections[1]).getAllByRole('button', { name: /proj/i })[0]
    expect(text(tatum)).toContain('+3.8')
    expect(tatum.classList.contains('over')).toBe(true)
    const brunson = within(sections[0]).getByRole('button', { name: /proj/i })
    expect(text(brunson)).toContain('−2.6')
    expect(brunson.classList.contains('under')).toBe(true)
    const link = screen.getByRole('link', { name: 'Jayson Tatum' })
    expect(link.getAttribute('href')).toBe('/players/201')
  })

  it('shows verdict badges, note, driver and minutes bump', async () => {
    await open()
    const row = (name: string) => screen.getByRole('link', { name }).closest('li')!
    const tatum = text(row('Jayson Tatum'))
    expect(tatum).toContain('START')
    expect(tatum).toContain('big night')
    expect(tatum).toContain('Usage +2.1')
    expect(tatum).toContain('+5 min · Jrue Holiday out')
    expect(text(row('Derrick White'))).toContain('SIT')
    expect(text(row('Jalen Brunson'))).toContain('Pace −2.6')
    expect(row('Jalen Brunson').querySelector('.min-bump')).toBeNull()
  })

  it('summary leads with the verdict', async () => {
    await open()
    const row = screen.getAllByRole('button', { name: /Jayson Tatum/ })[0]
    await userEvent.click(row)
    const panel = document.getElementById(row.getAttribute('aria-controls')!)!
    expect(text(panel.querySelector('.adj-summary')).startsWith('Start. Big night.')).toBe(true)
  })

  it('omits a team with no projections', async () => {
    mockApi({
      '/api/games/401': {
        ...matchup,
        projections: matchup.projections.filter((p) => p.team_id === 2),
      },
    })
    renderAt('/games/401')
    await screen.findByRole('heading', { name: 'NYK @ BOS' })
    expect(screen.queryByRole('region', { name: 'New York Knicks projections' })).toBeNull()
    expect(screen.getByRole('region', { name: 'Boston Celtics projections' })).toBeTruthy()
  })

  it('projection row expands to a summary and plain-English adjustments', async () => {
    await open()
    const row = screen.getAllByRole('button', { name: /proj/i })[1]
    expect(row.getAttribute('aria-expanded')).toBe('false')
    await userEvent.click(row)
    expect(row.getAttribute('aria-expanded')).toBe('true')
    const panel = document.getElementById(row.getAttribute('aria-controls')!)!
    expect(panel.hidden).toBe(false)
    expect(text(panel.querySelector('.adj-summary'))).toBe(
      'Start. Big night. Projected 44.0, 3.8 above the usual 40.2. Biggest factor: Usage (+2.1).',
    )
    const lines = within(panel).getAllByRole('listitem').map(text)
    expect(lines).toEqual([
      '+2.1Usage Holiday is OUTSome evidence · counts 50%',
      '+1.7Defense vs. position This opponent gives up 9% more FP per minute to forwardsSome evidence · counts 44%',
    ])
    expect(panel.querySelector('.adj-delta')!.classList.contains('over')).toBe(true)
    expect(text(panel.querySelector('.adj-legend'))).toContain('FP = fantasy points')
  })

  it('summary flags a biggest factor that rests on a thin sample', async () => {
    await open()
    const row = screen.getAllByRole('button', { name: /proj/i })[0]
    await userEvent.click(row)
    const panel = document.getElementById(row.getAttribute('aria-controls')!)!
    expect(text(panel.querySelector('.adj-summary'))).toBe(
      'Start. Projected 42.4, 2.6 below the usual 45.0. Biggest factor: Pace (−2.6).',
    )
    expect(within(panel).getByText('Thin sample · counts 13%')).toBeTruthy()
  })

  it('a delta that rounds to +0.0 is never colored under', async () => {
    await open()
    const row = screen.getAllByRole('button', { name: /proj/i })[0]
    await userEvent.click(row)
    const panel = document.getElementById(row.getAttribute('aria-controls')!)!
    const deltas = Array.from(panel.querySelectorAll('.adj-delta'))
    expect(deltas.map((d) => d.textContent)).toEqual(['−2.6', '+0.0'])
    expect(deltas[0].classList.contains('under')).toBe(true)
    expect(deltas[1].classList.contains('over')).toBe(true)
  })

  it('shows team strip', async () => {
    await open()
    expect(screen.getByText('7-3')).toBeTruthy()
    expect(screen.getByRole('heading', { level: 2, name: 'Team comparison' })).toBeTruthy()
    const bos = screen.getByRole('region', { name: 'BOS' })
    const chips = Array.from(bos.querySelectorAll('.dvp-chip')).map((c) => c.textContent)
    expect(chips).toEqual(['G +8%', 'C +1%', 'F −5%'])
    expect(screen.getByText('98.4 (lg 99.1)')).toBeTruthy()
    expect(within(screen.getByRole('region', { name: 'NYK' })).getAllByText('—')).toHaveLength(2)
    const series = screen.getByRole('link', { name: /NYK 104 @ BOS 112/ })
    expect(series.getAttribute('href')).toBe('/games/390')
    expect(text(series)).toContain('2026-11-20')
  })

  it('links both teams to their pages', async () => {
    await open()
    const hrefs = (name: string) =>
      screen.getAllByRole('link', { name }).map((a) => a.getAttribute('href'))
    expect(hrefs('BOS').every((h) => h === '/teams/2')).toBe(true)
    expect(hrefs('NYK').every((h) => h === '/teams/18')).toBe(true)
    const header = screen.getByRole('heading', { name: 'NYK @ BOS' })
    expect(within(header).getByRole('link', { name: 'NYK' }).getAttribute('href')).toBe('/teams/18')
    expect(within(header).getByRole('link', { name: 'BOS' }).getAttribute('href')).toBe('/teams/2')
    const strip = screen.getByRole('region', { name: 'NYK' })
    expect(within(strip).getByRole('link', { name: 'NYK' }).getAttribute('href')).toBe('/teams/18')
    const nyk = screen.getByRole('region', { name: 'New York Knicks projections' })
    expect(within(nyk).getByRole('link', { name: 'NYK' }).getAttribute('href')).toBe('/teams/18')
    const holiday = screen.getByRole('link', { name: 'Jrue Holiday' }).closest('li')!
    expect(within(holiday).getByRole('link', { name: 'BOS' }).getAttribute('href')).toBe('/teams/2')
  })

  it('shows OUT list with status and comment', async () => {
    await open()
    const item = screen.getByRole('link', { name: 'Jrue Holiday' }).closest('li')!
    expect(text(item)).toContain('BOS')
    expect(text(item)).toContain('Out')
    expect(text(item)).toContain('Left knee soreness')
  })

  it('shows engine note as banner', async () => {
    await open()
    expect(text(screen.getByRole('note'))).toContain('No injury report on file as of 2026-12-08 20:00 UTC')
  })

  it('unknown game shows not-found message without retry', async () => {
    mockApi({})
    renderAt('/games/999')
    expect(await screen.findByText('Game not found')).toBeTruthy()
    expect(screen.queryByRole('button', { name: 'Retry' })).toBeNull()
  })

  it('a team id matching neither side links by id', async () => {
    mockApi({
      '/api/games/401': { ...matchup, outs: [{ ...matchup.outs[0], team_id: 99 }] },
    })
    renderAt('/games/401')
    const holiday = (await screen.findByRole('link', { name: 'Jrue Holiday' })).closest('li')!
    expect(within(holiday).getByRole('link', { name: '99' }).getAttribute('href')).toBe('/teams/99')
    expect(within(holiday).queryByRole('link', { name: NYK.abbreviation })).toBeNull()
  })

  it('postponed matchup says not projected', async () => {
    mockApi({
      '/api/games/401': {
        ...matchup,
        game: { ...matchup.game, status: 'postponed' },
        projections: [],
        outs: [],
      },
    })
    renderAt('/games/401')
    expect(await screen.findByText(/Postponed — not projected/)).toBeTruthy()
    expect(screen.queryByRole('button', { name: /proj/i })).toBeNull()
  })
})
