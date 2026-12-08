import { Link, Route, Routes } from 'react-router'
import Matchup from './pages/Matchup'
import Schedule from './pages/Schedule'
import Teams from './pages/Teams'

// Placeholders until the matchup, team and player pages land.
function Placeholder({ name }: { name: string }) {
  return <p className="state">{name} is coming soon.</p>
}

export default function App() {
  return (
    <>
      <header className="topbar">
        <Link to="/" className="brand">
          Courtside
        </Link>
        <Link to="/teams">Teams</Link>
      </header>
      <main>
        <Routes>
          <Route path="/" element={<Schedule />} />
          <Route path="/day/:date" element={<Schedule />} />
          <Route path="/games/:id" element={<Matchup />} />
          <Route path="/teams" element={<Teams />} />
          <Route path="/teams/:id" element={<Placeholder name="Team" />} />
          <Route path="/players/:id" element={<Placeholder name="Player" />} />
        </Routes>
      </main>
    </>
  )
}
