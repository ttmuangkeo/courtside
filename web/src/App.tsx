import { Link, Route, Routes } from 'react-router'
import Matchup from './pages/Matchup'
import Player from './pages/Player'
import Schedule from './pages/Schedule'
import Team from './pages/Team'
import Teams from './pages/Teams'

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
          <Route path="/teams/:id" element={<Team />} />
          <Route path="/players/:id" element={<Player />} />
        </Routes>
      </main>
    </>
  )
}
