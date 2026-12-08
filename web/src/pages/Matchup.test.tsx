import { screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it } from 'vitest'
import { matchup } from '../test/fixtures'
import { mockApi, renderAt } from '../test/render'

const text = (el: HTMLElement | null) => el?.textContent ?? ''

async function open() {
  mockApi({ '/api/games/401': matchup })
  renderAt('/games/401')
  await screen.findByRole('heading', { name: 'NYK @ BOS' })
}

describe('Matchup', () => {
  it('ranks projections and colors over/under', async () => {
    await open()
    const rows = screen.getAllByRole('button', { name: /proj/i })
    expect(rows).toHaveLength(2)
    expect(text(rows[0])).toContain('Jayson Tatum')
    expect(text(rows[0])).toContain('+3.8')
    expect(rows[0].classList.contains('over')).toBe(true)
    expect(text(rows[1])).toContain('Jalen Brunson')
    expect(text(rows[1])).toContain('−2.6')
    expect(rows[1].classList.contains('under')).toBe(true)
    const link = screen.getByRole('link', { name: 'Jayson Tatum' })
    expect(link.getAttribute('href')).toBe('/players/201')
    expect(text(link.closest('li'))).toContain('BOS')
  })

  it('projection row expands to show every adjustment with reason and n', async () => {
    await open()
    const row = screen.getAllByRole('button', { name: /proj/i })[0]
    expect(row.getAttribute('aria-expanded')).toBe('false')
    await userEvent.click(row)
    expect(row.getAttribute('aria-expanded')).toBe('true')
    const list = document.getElementById(row.getAttribute('aria-controls')!)!
    expect(list.hidden).toBe(false)
    expect(text(list)).toContain('+2.1 · Holiday OUT: usage up')
    expect(text(list)).toContain('n=10')
    expect(text(list)).toContain('+1.7 · NYK allows more to SFs')
    expect(text(list)).toContain('n=8')
  })

  it('shows team strip', async () => {
    await open()
    expect(screen.getByText('7-3')).toBeTruthy()
    expect(screen.getByText('PG +8%')).toBeTruthy()
    expect(screen.getByText('C −5%')).toBeTruthy()
    expect(screen.queryByText(/SF/, { selector: '.dvp-chip' })).toBeNull()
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
    const brunson = screen.getByRole('link', { name: 'Jalen Brunson' }).closest('li')!
    expect(within(brunson).getByRole('link', { name: 'NYK' }).getAttribute('href')).toBe('/teams/18')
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
    expect(text(screen.getByRole('note'))).toContain('no injury report on file yet')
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
