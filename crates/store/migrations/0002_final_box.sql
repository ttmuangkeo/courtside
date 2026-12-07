-- When the box score of a *finished* game was first captured. `has_box_lines`
-- cannot distinguish a partial in-progress box from the final one, so the
-- scheduler keys "still needs its final box" off this column instead.
ALTER TABLE games ADD COLUMN final_box_at timestamptz;
