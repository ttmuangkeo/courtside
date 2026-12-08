import { screen, within } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { playerPage, NYK } from '../test/fixtures'
import { mockApi, renderAt } from '../test/render'

describe('Player page', () => {
  it('player page shows game log with FP and DNP rows', async () => {
    mockApi({ '/api/players/101': playerPage })
    renderAt('/players/101')

    expect(await screen.findByRole('heading', { name: 'Jayson Tatum' })).toBeTruthy()
    expect(screen.getByRole('link', { name: 'BOS' }).getAttribute('href')).toBe('/teams/2')

    const table = screen.getByRole('table', { name: 'Game log' })
    const headers = within(table).getAllByRole('columnheader').map((h) => h.textContent)
    expect(headers).toEqual(['Date', 'Opp', 'MIN', 'PTS', 'REB', 'AST', 'STL', 'BLK', 'TO', 'FG', '3PT', 'FT', 'FP'])

    const rows = within(table).getAllByRole('row')
    const played = within(rows[1]).getAllByRole('cell').map((c) => c.textContent)
    expect(played).toEqual(['2026-12-08', 'vs NYK', '36', '28', '8', '5', '1', '0', '2', '10-20', '3-8', '5-6', '47.3'])
    expect(within(rows[1]).getByRole('link', { name: 'NYK' }).getAttribute('href')).toBe('/teams/18')

    const dnp = within(rows[2])
    expect(dnp.getByText("COACH'S DECISION")).toBeTruthy()
    expect(dnp.getAllByRole('cell')).toHaveLength(3)
    expect(rows[2].textContent).not.toMatch(/\d\.\d/)
  })

  it('a line without stats or DNP reason shows DNP, not nulls', async () => {
    const bare = { ...playerPage.log[1], game_id: 380, opponent: NYK, dnp: null }
    mockApi({ '/api/players/101': { ...playerPage, log: [bare] } })
    renderAt('/players/101')

    const table = await screen.findByRole('table', { name: 'Game log' })
    const row = within(table).getAllByRole('row')[1]
    expect(within(row).getByText('DNP')).toBeTruthy()
    expect(row.textContent).not.toContain('null')
  })

  it('injury history with equal timestamps renders every entry', async () => {
    const at = '2026-12-06T12:00:00Z'
    const history = [
      { status: 'Out', comment: 'Wrist surgery', observed_at: at },
      { status: 'Questionable', comment: 'Sore ankle', observed_at: at },
    ]
    const consoleError = vi.spyOn(console, 'error')
    mockApi({ '/api/players/101': { ...playerPage, injury_history: history } })
    renderAt('/players/101')

    const heading = await screen.findByRole('heading', { name: 'Injury history' })
    expect(within(heading.parentElement!).getAllByRole('listitem')).toHaveLength(2)
    // React reports duplicate keys through console.error.
    expect(consoleError).not.toHaveBeenCalled()
    consoleError.mockRestore()
  })

  it('player page shows injury history newest first', async () => {
    mockApi({ '/api/players/101': playerPage })
    renderAt('/players/101')

    const heading = await screen.findByRole('heading', { name: 'Injury history' })
    const items = within(heading.parentElement!).getAllByRole('listitem')
    expect(items[0].textContent).toContain('Wrist surgery')
    expect(items[1].textContent).toContain('Sore ankle')
  })

  it('unknown player shows not-found message', async () => {
    mockApi({})
    renderAt('/players/999')
    expect(await screen.findByText('Player not found')).toBeTruthy()
  })
})
