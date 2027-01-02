"""Prices for the straightening search, tuned on real networks.

Printed maps run mostly along two axes. Measured the same way, 12 percent
of the track length is diagonal on the official Beijing map and 29 percent
on the London one.
"""

# Extra cost of one grid cell of diagonal track, per service.
DIAGONAL_COST = 0.5
# Turns by eighths of a circle: straight, 45, 90 and 135 degrees, reversal.
TURN_COST = (0.0, 1.0, 1.5, 60.0, 200.0)
# A bend between stations, relative to the base price.
BETWEEN_BEND_MULTIPLIER = 1.6

# A line with many interchanges is a trunk and pays up to three times as
# much for a turn. Closed rings pay half as much again.
MAIN_LINE_MULTIPLIER = 2.0
RING_TURN_MULTIPLIER = 1.5

# Keep the drawing inside a frame around its interchanges. Free tails may
# shrink further than the track between two junctions.
OUTWARD_COST = 0.35
FRAME_MARGIN = 0.12
TAIL_RETENTION = 0.6
TAIL_COMPRESSION = 0.7
NORMAL_COMPRESSION = 0.9

# The coarse stage allows one bend between junctions. The fine stage cuts
# longer runs so that they can bend twice. Lengths are in edges.
FINE_SPLIT_LENGTH = 2
TAIL_FINE_SPLIT_LENGTH = 6
COARSE_TIME_RATIO = 0.8

# Limits on pulling one line straight through several junctions at once.
PULL_SOLVE_SECONDS = 10.0
PULL_MAX_SPAN = 14
PULL_CANDIDATE_LIMIT = 400
