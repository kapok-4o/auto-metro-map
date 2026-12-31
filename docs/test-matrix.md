# Design test matrix

Start with the [design](design.md#what-a-good-map-looks-like). Each source link
opens the test definition. Copy the command beside it from the repository
root. The last part of a Rust selector is the function name. With `--exact`,
check that **one test ran**. A misspelled selector can exit successfully with
zero tests.

[Hard rules](#hard-rules) · [Soft measures](#soft-measures) ·
[Paper and station names](#paper-and-station-names) · [Transit drawing](#transit-drawing) ·
[Service continuations](#service-continuations) · [Layout results and previews](#layout-results-and-previews) ·
[Determinism](#determinism) · [Water](#water)

- **Default** runs under `cargo test --locked`. Some city loops skip absent files.
- **Ignored** requires `--ignored`. **Ignored + samples** also needs the data
  listed in that row. For commands using `METRO_FIXTURES`, put the additional
  JSON files in `world/` or change the directory in the command.
- **Example** runs with `--example` separately from the default suite.
  **Web** runs the Node suite against the built `web/src/metro.wasm` from
  the same revision. Use `npm --prefix web run test:wasm` to build and run it.
- **Gap** marks a claim without a direct assertion identified here. A row
  with a narrower check says what remains untested.

Check references offline with `python3 tools/check_matrix.py`. It checks
the source links, test definitions, commands and hard-error keys. It does
not build anything, check fixture availability or judge the assertions.
To exercise a broken selector without editing the matrix, run this from
the root and expect a nonzero exit and the offending row number.

```sh
sed 's/::off_axis_segment /::off_axis_segment_does_not_exist /' docs/test-matrix.md | python3 tools/check_matrix.py -
```

## Scoring

These tests set fields on a report. The next sections exercise the
measurements on drawings. In a measured report, zero `hard_violations`
implies zero for every hard key, including those without a separate
zero assertion.

| Rule and evidence | Run | Source and command |
|---|---|---|
| `hard_errors` is empty at 100 points. Injecting each key alone yields only that key, count one and a 1,000 point loss. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L76)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::each_hard_error_has_one_key_and_costs_a_thousand_points -- --exact` |
| `hard_violations` sums occurrences. Two missing hops and one extra cost 3,000 points. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L115)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::hard_penalties_count_occurrences_across_categories -- --exact` |
| `score` is 89.2 with bend, transfer, coverage and lane penalties together. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L123)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::bends_transfers_missing_names_and_lane_changes_have_separate_costs -- --exact` |
| Both detour terms, ring, spacing and bearing penalties give 79.8 together. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L132)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::detours_ring_spacing_and_direction_use_their_own_scales -- --exact` |
| Two missing names, two tilted names and two flips give 96.25. Each score example checks a combined value. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L147)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::tilted_names_are_weighted_by_coverage_and_flips_by_hops -- --exact` |
| Setting `short_bends`, `near_parallel` or `added_crossings` individually leaves the score and hard counts unchanged. Other diagnostics are outside this test. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L155)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::diagnostics_do_not_change_the_score -- --exact` |
| An empty report finishes at 100. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L171)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::score_is_finite_without_stations_or_hops -- --exact` |
| Candidate selection keeps a clean drawing over one with another label and a hard fault. | Default | [lib.rs](../crates/auto-metro-map/src/lib.rs#L511)<br>`cargo test --locked -p auto-metro-map --lib layout_tests::another_name_cannot_hide_a_fault -- --exact` |

## Hard rules

The keys come from [Report::hard_errors](../crates/auto-metro-map/src/quality.rs).
The clean three-stop drawing below is the common control for stations,
hops, bearings and label clearance. The cases in `quality_tests.rs`
construct the faults directly, independently of route search.

### Stations and services

| Rule and evidence | Run | Source and command |
|---|---|---|
| `missing_stations` and all other hard counts stay zero with reversed stations, tracks and one course. Two hops and three names still score 100. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L179)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::clean_map_and_reordered_tracks -- --exact` |
| `missing_stations` is one after replacing an ID with a duplicate at the same station count. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L194)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::missing_station_even_at_equal_count -- --exact` |
| `missing_stations` requires finite positions. **Gap** for an isolated nonfinite position. This case mixes NaN, invalid indices and empty track, checking only a positive hard total for each API. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L432)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::bad_geometry_and_indices_do_not_panic -- --exact` |
| `duplicate_stations` counts one extra copy of a known ID as the only fault. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L1082)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::station_multiplicity_and_stop_sets_are_independent_of_hops -- --exact` |
| `extra_stations` is the sole fault when that copy becomes a distant unknown station. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L1082)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::station_multiplicity_and_stop_sets_are_independent_of_hops -- --exact` |
| `wrong_station_lines` counts one faulty marker for empty, repeated, invalid or surplus stopping lines. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L1082)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::station_multiplicity_and_stop_sets_are_independent_of_hops -- --exact` |
| `wrong_station_lines` stays clear when reversing the line table and remapping all references. Replacing a track service then produces one missing and one extra hop. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L680)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::matching_uses_line_ids_and_checks_each_shared_service -- --exact` |
| `invalid_station_groups` counts a split station with its connector removed or with an out-of-range marker. | Default | [hubs.rs](../crates/auto-metro-map/tests/hubs.rs#L257)<br>`cargo test --locked -p auto-metro-map --test hubs a_connector_cannot_hide_a_bad_hop_or_a_bad_drawing -- --exact` |
| `long_connectors` is one after moving a linked marker ten cells. | Default | [hubs.rs](../crates/auto-metro-map/tests/hubs.rs#L257)<br>`cargo test --locked -p auto-metro-map --test hubs a_connector_cannot_hide_a_bad_hop_or_a_bad_drawing -- --exact` |
| `connector_hits` detects a marker on the connector, a track crossing it and a track running along it. | Default | [hubs.rs](../crates/auto-metro-map/tests/hubs.rs#L257)<br>`cargo test --locked -p auto-metro-map --test hubs a_connector_cannot_hide_a_bad_hop_or_a_bad_drawing -- --exact` |
| `missing_hops` still detects a deleted course when graph edges are cleared. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L201)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::missing_hop_even_if_graph_drops_it -- --exact` |
| `missing_hops` counts one after dropping a single service from a shared track. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L420)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::lanes_are_compared_in_direction_of_travel -- --exact` |
| `missing_hops` stays clear. Split tracks through an explicit crossing give two hops, four stations and no hard errors in both measurement APIs. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L634)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::a_crossing_node_is_not_a_station_or_a_break_in_a_hop -- --exact` |
| `extra_hops` and missing hops are both one when a duplicate replaces a course. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L209)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::extra_hop_in_place_of_another -- --exact` |
| `extra_hops` counts only the bad copy alongside the correct course, in either order. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L700)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::a_spurious_service_cannot_displace_the_correct_hop -- --exact` |
| `extra_hops` stays clear for a tail used twice but drawn once. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L589)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::a_loop_with_a_return_trip_has_no_turn_at_its_terminus -- --exact` |

### Bearings, turns and junctions

| Rule and evidence | Run | Source and command |
|---|---|---|
| `off_axis_segments` is one for a run of two cells and a rise of one. The score is negative. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L217)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::off_axis_segment -- --exact` |
| `acute_angles` and `bends_over_90` each count the same sharp station turn once. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L404)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::sharp_turn_at_a_station -- --exact` |
| `acute_angles` stays zero for three right-angle bends. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L549)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::detours_and_spacing_use_whole_hops -- --exact` |
| `acute_angles` counts one reversal and only one hard fault for A–B–A. Separate A–B and B–A paths are clean. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L1205)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::a_return_along_the_same_track_counts_only_the_interior_reversal -- --exact` |
| `acute_angles` excludes the retraced terminus of a loop with a tail. A longer out-and-back still has one reversal. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L589)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::a_loop_with_a_return_trip_has_no_turn_at_its_terminus -- --exact` |
| `acute_angles` stays zero for an octagon with eight bends including the closure. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L578)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::ring_turns_include_the_closure_in_both_directions -- --exact` |
| `wrong_station_order` goes from a clean junction to one fault when one arm is reflected. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L411)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::reversed_cyclic_order -- --exact` |

### Contacts and crossings

| Rule and evidence | Run | Source and command |
|---|---|---|
| `station_hits` counts a marker 0.35 cells from a double track but clears it at 0.37. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L224)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::station_hit_includes_the_whole_bundle -- --exact` |
| `station_hits` allows an express in the stopping bundle. Adding a separate through track counts one hit. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L233)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::express_lanes_share_a_platform_only_with_their_own_bundle -- --exact` |
| `track_overlaps` counts a reversed collinear interval once. The clean straight control has adjacent ends only. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L337)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::overlapping_tracks -- --exact` |
| `track_overlaps` counts a retraced stretch once alongside an acute turn. A self-crossing instead raises the false crossing count. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L659)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::self_crossing_and_reversal_are_not_ordinary_bends -- --exact` |
| `false_crossings` allows one real crossing. Three meetings count as two faults with that precedent and three without it. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L360)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::only_one_real_crossing_is_allowed -- --exact` |
| `touching_corners` counts a tangent once with zero false crossings, even at a real crossing. Passing through or meeting at a transfer clears the fault. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L747)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::tangencies_are_hard_even_at_a_reference_crossing -- --exact` |
| `touching_corners` distinguishes a bent through crossing from a touch after an endpoint moves and both courses reverse. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L1053)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::turning_at_a_crossing_is_not_enough_to_call_it_a_touch -- --exact` |
| `touching_corners` counts unrelated coincident ends but allows a real shared stop. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L1074)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::coincident_ends_need_a_real_transfer -- --exact` |

### Names and arrows

| Rule and evidence | Run | Source and command |
|---|---|---|
| `wrong_labels` accepts wrapped main and translated names. Joining words without a break, a wrong name or a blank row fails. Omitting the label is hard-clean. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L1100)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::translated_and_wrapped_names_must_still_spell_the_station_name -- --exact` |
| `label_track_overlaps` changes from one to zero as the baseline moves from 0.31 to 0.33 cells away. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L374)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::label_on_track -- --exact` |
| `label_track_overlaps` changes from zero to one at the same position with text size 0.4 instead of the default. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L721)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::text_size_and_mixed_widths_follow_the_baseline_anchor -- --exact` |
| `label_marker_overlaps` counts one name on its own marker. The clean control puts the names clear of their markers. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L383)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::label_on_marker -- --exact` |
| `label_label_overlaps` is zero until a rotated second row is added, then one. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L390)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::rotated_labels_touch_only_on_second_row -- --exact` |
| `label_label_overlaps` changes from one to zero at the clearance boundary and back after reducing the gap by 0.0001 on five examples. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L1165)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::horizontal_name_collisions_at_five_measured_baselines -- --exact` |
| `ambiguous_labels` allows a tie. Shifting by 0.01 costs one hard fault. Adding another row still counts one ambiguous name. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L245)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::a_nearer_station_counts_once_per_name_and_ties_are_allowed -- --exact` |
| `ambiguous_labels` detects an intervening track with zero track and marker overlaps. Moving the name to the clear side fixes it. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L260)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::an_intervening_track_can_confuse_a_name_without_touching_it -- --exact` |
| `ambiguous_labels` excludes the owner's track even with an inserted vertex. An actual label–track collision still counts. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L270)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::the_owners_track_is_not_an_intervening_line -- --exact` |
| `ambiguous_labels` counts a marker between station and name without physical label–marker overlap. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L280)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::an_intervening_marker_counts_once_without_touching_the_name -- --exact` |
| `ambiguous_continuations` is clear with two tails each at least 0.025 cells closer to its owner. Moving one tail to the other stop yields one fault. | Default | [continuations.rs](../crates/auto-metro-map/tests/continuations.rs#L125)<br>`cargo test --locked -p auto-metro-map --test continuations two_nearby_arrows_point_from_their_own_cut_stations -- --exact` |

## Soft measures

[Design goals](design.md#soft-measures) include preferences beyond the
score. The first table covers the measured inputs to the penalties above.
The second separates additional observations from scoring tests.

### Route, spacing and lettering

| Rule and evidence | Run | Source and command |
|---|---|---|
| `bends` and `bends_at_interchanges` distinguish a through turn from an ordinary turn or a straight transfer. Shared turns count once. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L322)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::only_through_bends_at_transfers_get_an_extra_cost -- --exact` |
| `worst_detour`, `detours_over_1_5` and `spacing` use whole courses. A doubled course gives 2, 1 and 2. Exactly 1.5 does not count and an off-axis shortcut bottoms out at 1. The two-hop case cannot distinguish all P90/P10 conventions. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L549)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::detours_and_spacing_use_whole_hops -- --exact` |
| `ring_error` is zero on the eight-corner example and 45 on a square. Only one traversal of the octagon is supplied. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L578)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::ring_turns_include_the_closure_in_both_directions -- --exact` |
| `ring_error` increases by 22.5/3 for unequal sides despite uniform stops. Inserting a vertex changes nothing. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L612)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::unequal_sides_cost_more_even_with_unit_station_intervals -- --exact` |
| `ring_error` rises by 22.5/8 when only the stop intervals change. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L623)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::uneven_stop_spacing_costs_more_on_identical_sides -- --exact` |
| `ring_error` excludes a tail and is zero for an out-and-back. **Gap** for averaging several complete rings and for a distinct rounded-rectangle preference. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L602)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::a_tail_is_excluded_from_ring_lengths -- --exact` |
| `direction_error` measures 90° after rotating the transfer pair with an ordinary station between them. This single pair does not exercise averaging. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L562)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::transfer_bearings_skip_ordinary_stations -- --exact` |
| `labelled` counts one distinct owner despite a duplicate, a blank and an unknown ID. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L669)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::blank_and_duplicate_labels_do_not_raise_coverage -- --exact` |
| `labelled` falls to zero when the only named station is removed. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L713)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::labels_for_missing_stations_do_not_count -- --exact` |
| `horizontal_ratio` is 0.5 with one horizontal and one rotated name. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L390)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::rotated_labels_touch_only_on_second_row -- --exact` |
| `label_flips` counts both neighbours of a changed middle name. A simultaneous side and angle change counts once per pair. A transfer interrupts the comparison. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L289)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::flips_compare_neighbours_on_one_straight_stretch -- --exact` |
| `label_flips` skips corners and does not bridge a missing name. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L309)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::flips_stop_at_a_corner_or_a_missing_label -- --exact` |
| `parallel_crossings` changes from one to zero when lane order is corrected on a reversed track. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L420)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::lanes_are_compared_in_direction_of_travel -- --exact` |
| `parallel_crossings` at a split goes from zero to one with a lane swap and back to zero with the approach reversed. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L444)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::lanes_at_a_fork_follow_their_exits -- --exact` |
| Walking distance cannot grow in this fit and opening example. There is no separate walk-length term in the score. | Default | [space_tests.rs](../crates/auto-metro-map/src/space_tests.rs#L415)<br>`cargo test --locked -p auto-metro-map --lib space_tests::a_walk_can_turn_but_must_not_stretch -- --exact` |
| Both names survive even though a short walk ends up longer than 0.1 cells. | Default | [space_tests.rs](../crates/auto-metro-map/src/space_tests.rs#L430)<br>`cargo test --locked -p auto-metro-map --lib space_tests::a_name_can_take_priority_over_an_impossibly_short_walk -- --exact` |

### Additional diagnostics

| Rule and evidence | Run | Source and command |
|---|---|---|
| `on_axis` is 1 on the clean control. **Gap** for the length-weighted fraction on mixed bearings. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L179)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::clean_map_and_reordered_tracks -- --exact` |
| `short_bends` ignores a straight subdivision at the half-cell limit. A shorter arm counts once, as do two short arms at one corner. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L1129)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::short_bends_use_whole_arms_and_count_the_corner_once -- --exact` |
| `kinks` counts a shared return to heading at three cells but excludes 3.01, and also checks bends within one course. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L732)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::short_return_to_heading_across_stations_counts_once_per_course -- --exact` |
| `walk_triangles` counts independent cycles, including a quadrilateral and its diagonal. Duplicate, invalid and collinear edges add no cycle. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L763)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::walk_loops_use_only_distinct_drawn_edges -- --exact` |
| `near_parallel` measures three common cells after splitting and reversing a track. Touching ink, a one-cell gap and a single shared stroke give zero. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L927)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::parallel_length_clips_reversed_and_split_tracks_and_excludes_touching_ink -- --exact` |
| `near_parallel` on offset diagonals measures √2 cells. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L1068)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::parallel_diagonals_use_perpendicular_distance_and_along_track_length -- --exact` |
| `near_parallel` counts four cells of a line beside itself, with and without intervening stops. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L1117)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::a_line_can_run_close_to_itself_with_or_without_intermediate_stops -- --exact` |
| `spacing_median` and `spacing_worst` are 3 and 5 for ratios 1 and 5. Changing one course to a detour brings both to 1. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L940)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::line_spacing_weights_lines_equally_and_uses_distance_along_track -- --exact` |
| `spacing_worst` includes the express interval over an intermediate local stop and drops it when track goes missing. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L1043)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::a_local_train_does_not_split_a_fast_trains_interval -- --exact` |
| `empty` goes from zero to over 0.6 with a long tail. This bounds the fraction without testing the sample grid resolution. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L1021)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::a_long_tail_opens_up_large_empty_areas -- --exact` |
| `missing_important_names` and `missing_ordinary_names` separate termini, walking links and transfers from ordinary stops. A closed ring has no termini. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L777)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::missing_names_separate_transfers_and_termini_from_ordinary_stops -- --exact` |
| `slanted_on_vertical` and `side_switches` distinguish a tilt from a change of side. Reversing track direction does not hide two switches. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L793)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::slanted_names_require_vertical_track_and_side_changes_ignore_angle -- --exact` |
| `side_switches` requires the same service to continue straight through a transfer. The ordinary-stop flip count stays zero. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L1030)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::a_service_must_continue_straight_on_its_own_line -- --exact` |

### Text measurements

| Rule and evidence | Run | Source and command |
|---|---|---|
| Placement and measurement agree on mixed-script widths. The test checks the second row centre at 1.15 baseline spacing and a wide-name contact threshold. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L1143)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::wide_names_use_the_same_width_and_leading_as_placement -- --exact` |
| A rotated mixed-width row has half extents 0.54 and 0.2 at size 0.4. The collision result uses the selected base size. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L721)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::text_size_and_mixed_widths_follow_the_baseline_anchor -- --exact` |
| The Classic SVG reserves 45.12 pixels for WWWW using `textLength` and checks the ink box. Installed font outlines are outside this test. | Default | [tests.rs](../crates/auto-metro-map/src/svg/tests.rs#L1104)<br>`cargo test --locked -p auto-metro-map --lib svg::tests::a_single_row_gets_the_width_reserved_for_its_glyphs -- --exact` |
| `label_fill` matches the widest row times the two-row height divided by the rendered viewBox area for a rotated, scaled name, natural and fitted. **Gap** for walking-transfer rewrapping and isolating badge, arrow and river contributions. | Default | [tests.rs](../crates/auto-metro-map/src/svg/tests.rs#L10)<br>`cargo test --locked -p auto-metro-map --lib svg::tests::label_fill_uses_typeset_station_boxes_and_the_svg_viewbox -- --exact` |

## Paper and station names

Compare the [paper design](design.md#paper-and-station-names) with the
stage-level checks first. A good final ratio alone cannot tell which
projection, pivot or rotation won.

### Compaction and fitting

| Rule and evidence | Run | Source and command |
|---|---|---|
| Finishing preserves directed segment bearings, fits all names without flips or hard faults and does not lengthen paired walks. This loop skips missing cities and routing failures. | Default | [space_tests.rs](../crates/auto-metro-map/src/space_tests.rs#L17)<br>`cargo test --locked -p auto-metro-map --lib space_tests::city_spacing_preserves_the_routed_bearings -- --exact` |
| On a synthetic row all seven names keep one angle and side. This tests placement separately from compaction. | Default | [label.rs](../crates/auto-metro-map/src/label.rs#L2176)<br>`cargo test --locked -p auto-metro-map --lib label::tests::a_single_tight_gap_tilts_the_whole_row -- --exact` |
| Fitting and reopening scale the sides of a closed course by the same factor. | Default | [space_tests.rs](../crates/auto-metro-map/src/space_tests.rs#L330)<br>`cargo test --locked -p auto-metro-map --lib space_tests::corners_keep_their_proportions -- --exact` |
| A fork with two anchored approaches can still offer its free tail, including its terminal split. | Default | [fold.rs](../crates/auto-metro-map/src/space/fold.rs#L840)<br>`cargo test --locked -p auto-metro-map --lib space::fold::tests::a_fork_can_have_two_fixed_approaches_and_a_free_tail -- --exact` |
| A contracted right angle keeps two bends and the original horizontal and vertical ends. | Default | [local_layout.rs](../crates/auto-metro-map/tests/local_layout.rs#L12)<br>`cargo test --locked -p auto-metro-map --test local_layout contraction_keeps_the_two_steps_of_a_right_angle -- --exact` |
| A rotating transfer and its approaches stay straight with direction error below 8 degrees. | Default | [local_layout.rs](../crates/auto-metro-map/tests/local_layout.rs#L21)<br>`cargo test --locked -p auto-metro-map --test local_layout a_transfer_interval_can_rotate_with_its_approaches -- --exact` |
| Each through service keeps a straight approach on at least one side of the shared trunk. | Default | [local_layout.rs](../crates/auto-metro-map/tests/local_layout.rs#L28)<br>`cargo test --locked -p auto-metro-map --test local_layout shared_trunk_distributes_turns_between_services -- --exact` |
| Uniform intervals keep the worst spacing ratio at most 1.01 and fill at least 4% of the page with labels. | Default | [local_layout.rs](../crates/auto-metro-map/tests/local_layout.rs#L41)<br>`cargo test --locked -p auto-metro-map --test local_layout compact_uniform_intervals_even_when_the_spacing_ratio_is_perfect -- --exact` |
| The two gaps at a walking transfer agree within 0.5% and both links survive. | Default | [local_layout.rs](../crates/auto-metro-map/tests/local_layout.rs#L49)<br>`cargo test --locked -p auto-metro-map --test local_layout a_free_end_can_share_space_without_moving_a_walking_transfer -- --exact` |
| A short terminal beside a fixed span keeps the worst spacing ratio at most 1.5 without adding bends. | Default | [local_layout.rs](../crates/auto-metro-map/tests/local_layout.rs#L62)<br>`cargo test --locked -p auto-metro-map --test local_layout a_short_terminal_next_to_a_fixed_long_span_gets_some_room -- --exact` |
| On selected approaches in optional city files, the middle leg between two matching headings is at least one cell. Missing cities are skipped. This checks final geometry, without forcing a repair. | Default | [determinism.rs](../crates/auto-metro-map/tests/determinism.rs#L329)<br>`cargo test --locked -p auto-metro-map --test determinism short_crossing_approaches -- --exact` |
| Service rank counts a walk once per stop and breaks ties in canonical order. | Default | [skeleton.rs](../crates/auto-metro-map/src/skeleton.rs#L116)<br>`cargo test --locked -p auto-metro-map --lib skeleton::tests::walking_transfers_count_and_ties_use_canonical_order -- --exact` |
| A pinned side aligns two disjoint spans while leaving a diagonal alone. | Default | [skeleton.rs](../crates/auto-metro-map/src/route/skeleton.rs#L182)<br>`cargo test --locked -p auto-metro-map --lib route::skeleton::tests::a_fixed_side_claims_two_corridors_but_leaves_a_diagonal_free -- --exact` |
| A trunk may stretch or translate but cannot acquire a dogleg. | Default | [skeleton.rs](../crates/auto-metro-map/src/route/skeleton.rs#L171)<br>`cargo test --locked -p auto-metro-map --lib route::skeleton::tests::spacing_can_stretch_a_trunk_but_cannot_introduce_a_dogleg -- --exact` |
| Common rows preserve feeder bearings and exclude overlaps and a single service. | Default | [axes.rs](../crates/auto-metro-map/src/space/compact/axes.rs#L180)<br>`cargo test --locked -p auto-metro-map --lib space::compact::axes::tests::separated_services_can_share_a_row_without_rotating_the_feeder -- --exact` |
| Sharing even a tight approach preserves the normal width of each color. | Default | [tests.rs](../crates/auto-metro-map/src/svg/tests.rs#L912)<br>`cargo test --locked -p auto-metro-map --lib svg::tests::a_tight_turn_keeps_the_normal_pen_and_platform_at_its_approach -- --exact` |
| A shorter route must keep type legible and avoid extra turns at transfers. | Default | [skeleton.rs](../crates/auto-metro-map/src/skeleton.rs#L124)<br>`cargo test --locked -p auto-metro-map --lib skeleton::tests::fewer_bends_cannot_buy_smaller_names_or_more_turns_at_transfers -- --exact` |
| Prune the approach to a ring before classifying it. | Default | [skeleton.rs](../crates/auto-metro-map/src/skeleton.rs#L138)<br>`cargo test --locked -p auto-metro-map --lib skeleton::tests::a_terminal_branch_does_not_hide_the_ring -- --exact` |
| An extension must clear its own strokes at the final pen size. | Default | [grow_tests.rs](../crates/auto-metro-map/src/grow_tests.rs#L1309)<br>`cargo test --locked -p auto-metro-map --lib grow::tests::a_fold_that_clears_the_default_pen_can_overlap_after_enlargement -- --exact` |
| A horizontal slide preserves a one-cell interval, shortens a longer one and keeps the transverse segment vertical and the same length. | Default | [compact.rs](../crates/auto-metro-map/src/space/compact.rs#L1591)<br>`cargo test --locked -p auto-metro-map --lib space::compact::tests::a_short_interval_does_not_pin_the_rest_of_the_row -- --exact` |
| A diagonal run is redistributed evenly without moving the endpoints. | Default | [compact.rs](../crates/auto-metro-map/src/space/compact.rs#L1677)<br>`cargo test --locked -p auto-metro-map --lib space::compact::tests::ordinary_stops_take_equal_steps_between_fixed_ends -- --exact` |
| Two adjacent names fit their two half widths and one em on the same side of a straight run. | Default | [pitch.rs](../crates/auto-metro-map/src/space/compact/pitch.rs#L619)<br>`cargo test --locked -p auto-metro-map --lib space::compact::pitch::tests::three_long_names_on_one_side -- --exact` |
| A central hop needs four fifths of the median of the straight intervals outside the centre. | Default | [pitch.rs](../crates/auto-metro-map/src/space/compact/pitch.rs#L678)<br>`cargo test --locked -p auto-metro-map --lib space::compact::pitch::tests::the_central_interval_gets_four_fifths_of_the_outside_median -- --exact` |
| A short central hop opens proportionally when the intervals outside the centre get longer. | Default | [pitch.rs](../crates/auto-metro-map/src/space/compact/pitch.rs#L692)<br>`cargo test --locked -p auto-metro-map --lib space::compact::pitch::tests::a_short_central_interval_keeps_its_share_if_the_outside_grows -- --exact` |
| A thousand small networks preserve order, bearings, name coverage and page area bounds across repeated layouts. | Default | [pitch.rs](../crates/auto-metro-map/src/space/compact/pitch.rs#L715)<br>`cargo test --locked -p auto-metro-map --lib space::compact::pitch::tests::random_small_networks_keep_their_shape_and_names -- --exact` |
| Fitting shortens a course while keeping the isolated marker clear. | Default | [space_tests.rs](../crates/auto-metro-map/src/space_tests.rs#L360)<br>`cargo test --locked -p auto-metro-map --lib space_tests::a_bend_cannot_move_through_an_isolated_stop -- --exact` |
| The sample interval split at a crossing gets 0.25 cells on each part, alongside budgets of 0.5 and zero. This exercises one service. | Default | [slack.rs](../crates/auto-metro-map/src/space/paper/slack.rs#L37)<br>`cargo test --locked -p auto-metro-map --lib space::paper::slack::tests::a_crossing_shares_the_stop_interval_budget -- --exact` |
| Opposite offsets mirror one another, central steps gain more than outer ones and the unsupported vertical resize fails. | Default | [paper.rs](../crates/auto-metro-map/src/space/paper.rs#L818)<br>`cargo test --locked -p auto-metro-map --lib space::paper::tests::a_symmetric_course_keeps_its_shape_and_opens_the_centre -- --exact` |
| No isolated assertions for projecting branches around a dense centre, pivoting a sparse branch, sharing reductions across axes, moving parallel tracks together or taking the most restrictive shared-service budget. | Gap | — |

### Painted sheet and omissions

| Rule and evidence | Run | Source and command |
|---|---|---|
| Vienna at 0.62 and 1.78 checks `Map::aspect` against SVG width/height, signed error within 3%, full names, zero hard faults, bends at most 110% of natural and ring error within the upper tolerance. | Default | [paper.rs](../crates/auto-metro-map/tests/paper.rs#L25)<br>`cargo test --locked -p auto-metro-map --test paper poster_and_landscape_fit_the_painted_drawing -- --exact` |
| A rigid two-stop case misses 0.07 by more than 3%. Extreme finite targets give finite results. Zero, negative, NaN and infinity return `InvalidAspectRatio`. | Default | [paper.rs](../crates/auto-metro-map/tests/paper.rs#L34)<br>`cargo test --locked -p auto-metro-map --test paper rigid_network_reports_the_shortfall -- --exact` |
| A horizontal corridor becomes vertical on a portrait sheet, with twelve horizontal names and no hard faults. The particular rotation strategy is not asserted. | Default | [paper.rs](../crates/auto-metro-map/tests/paper.rs#L56)<br>`cargo test --locked -p auto-metro-map --test paper a_long_route_can_turn_without_skewing_tracks_or_text -- --exact` |
| Repositioning the legend changes the width and produces 300 by 140 bounds. | Default | [tests.rs](../crates/auto-metro-map/src/svg/tests.rs#L1200)<br>`cargo test --locked -p auto-metro-map --lib svg::tests::paper_can_move_the_legend_to_spend_space_on_one_axis -- --exact` |
| Measuring and painting agree on bounds, badges and drawn walks for the example. | Default | [tests.rs](../crates/auto-metro-map/src/svg/tests.rs#L1230)<br>`cargo test --locked -p auto-metro-map --lib svg::tests::measuring_a_paper_candidate_uses_the_same_bounds_without_markup -- --exact` |
| Across available examples and five targets, the panel clears the drawing, credit words survive and SVG aspect agrees with the fit and stays within 3% of target. | Default | [tests.rs](../crates/auto-metro-map/src/svg/tests.rs#L564)<br>`cargo test --locked -p auto-metro-map --lib svg::tests::paper_legends_keep_full_words_and_clear_tracks_and_names -- --exact` |
| A protected walk displaces the usual choice. Coincident endpoints put the pair in the page omissions. This sets `Map::protected_walks` directly. | Default | [tests.rs](../crates/auto-metro-map/src/svg/tests.rs#L1269)<br>`cargo test --locked -p auto-metro-map --lib svg::tests::protected_walks_win_over_the_shortest_tree_and_missing_ink_is_reported -- --exact` |
| A free terminus gets a badge. An oversized label blocks it and the page reports the omitted line and station IDs. | Default | [tests.rs](../crates/auto-metro-map/src/svg/tests.rs#L1288)<br>`cargo test --locked -p auto-metro-map --lib svg::tests::paper_reports_badges_that_cannot_clear_a_terminal_name -- --exact` |
| The page tests do not establish end-to-end propagation of `Options::important_links`, all naturally visible walks or `Map::paper_omissions`, nor force a badge leader or margin adjustment. | Gap | — |
| `paper` compares `long_hop_ratio` and `centre_area` with `measure_paper` on the natural map. Only portrait targets enforce ≤120% and ≥80% respectively. All five targets enforce fit, names, hard counts, bend and ring bounds and timing. Uses Chengdu, London and Vienna. | Ignored | [determinism.rs](../crates/auto-metro-map/tests/determinism.rs#L235)<br>`cargo test --locked --release -p auto-metro-map --test determinism paper_layouts -- --exact --ignored --nocapture` |
| Both sides use the same paper measurement. No independent expected value here for the longest tenth divided by the median, the chosen geographic cluster or its convex hull fraction. | Gap | — |
| The first `label_scales` entry sets every station size and the two transfers are bold. Zero, decreasing and NaN scales fail. | Default | [continuations.rs](../crates/auto-metro-map/tests/continuations.rs#L67)<br>`cargo test --locked -p auto-metro-map --test continuations legacy_tiers_use_one_size_and_bold_transfers -- --exact` |
| Extreme invalid scales fail in layout and growth. Hidden text reports `label_coverage` of 0/7. **Gap** at exactly 1 and 256 pixels. | Default | [continuations.rs](../crates/auto-metro-map/tests/continuations.rs#L151)<br>`cargo test --locked -p auto-metro-map --test continuations new_names_inherit_the_existing_size -- --exact` |
| `paper presets lay out the map again and set the SVG export dimensions` checks Vienna presets, PNG rounding, SVG ratios and restoration of the original SVG. | Web | [wasm.mjs](../web/tests/wasm.mjs#L170)<br>`node --experimental-strip-types --test web/tests/wasm.mjs` |

## Transit drawing

The [transit style](design.md#transit-drawing) adds rendering decisions
beyond the geometric report. See also the two-style checksums below.

| Rule and evidence | Run | Source and command |
|---|---|---|
| Word and suffix examples exercise the splitter. Short names can remain whole. This does not exercise the entire transit search order. | Default | [label.rs](../crates/auto-metro-map/src/label.rs#L2329)<br>`cargo test --locked -p auto-metro-map --lib label::tests::widths_and_breaks -- --exact` |
| In a conflict over the only usable spot the busiest transfer wins. | Default | [label.rs](../crates/auto-metro-map/src/label.rs#L2404)<br>`cargo test --locked -p auto-metro-map --lib label::tests::the_busiest_transfer_gets_the_only_clear_position -- --exact` |
| Selected Chengdu interchanges use horizontal hub type and at most two rows. The map title matches the local name. | Default | [tests.rs](../crates/auto-metro-map/src/svg/tests.rs#L1444)<br>`cargo test --locked -p auto-metro-map --lib svg::tests::central_chengdu_interchanges_read_horizontally -- --exact` |
| London and Vienna check painted rows against each other and rail ink in the light theme, missing badges, and service colours in tracks, badges and the key in both themes. | Default | [tests.rs](../crates/auto-metro-map/src/svg/tests.rs#L1339)<br>`cargo test --locked -p auto-metro-map --lib svg::tests::transit_names_fit_both_sides_of_a_transfer -- --exact` |
| Sample lanes retain their outer width, inner colour and at least 3:1 edge contrast, with expected badge lettering. The test bounds edge thickness without proving the first qualifying shade. | Default | [tests.rs](../crates/auto-metro-map/src/svg/tests.rs#L1417)<br>`cargo test --locked -p auto-metro-map --lib svg::tests::low_contrast_lanes_keep_their_width_and_fill -- --exact` |
| Per-service SVG colours in both themes. Needs the four bundled examples and 163 extra JSON files. | Ignored + samples | [tests.rs](../crates/auto-metro-map/src/svg/tests.rs#L1391)<br>`METRO_FIXTURES="$PWD/world" cargo test --locked --release -p auto-metro-map --lib svg::tests::route_colors_match_extended_inputs -- --exact --ignored --nocapture` |
| Chengdu checks both rows, smaller English type, full coverage, local title and clear ink. No exact 67% assertion. | Default | [tests.rs](../crates/auto-metro-map/src/svg/tests.rs#L1458)<br>`cargo test --locked -p auto-metro-map --lib svg::tests::bilingual_station_names_keep_the_full_translation -- --exact` |
| These examples do not pin down every pitch and type multiplier, label search priority, bilingual spacing factor, repeat-badge interval or legend size formula. | Gap | — |

## Service continuations

See [cuts](design.md#service-continuations) and the arrow ownership
counter under [hard rules](#names-and-arrows).

| Rule and evidence | Run | Source and command |
|---|---|---|
| The visible service shrinks, a shared station survives on another line and the omitted stop maps to `None`. The report is clean and fully labelled. The one arrow uses the translated destination and escaped SVG. | Default | [continuations.rs](../crates/auto-metro-map/tests/continuations.rs#L29)<br>`cargo test --locked -p auto-metro-map --test continuations the_cut_keeps_other_services_and_marks_one_destination -- --exact` |
| Two valid cuts remove both termini. Unmatched and crossing cuts return `InvalidCut`. | Default | [continuations.rs](../crates/auto-metro-map/tests/continuations.rs#L52)<br>`cargo test --locked -p auto-metro-map --test continuations two_ends_can_be_shortened_and_invalid_cuts_are_errors -- --exact` |
| An unserved station raises one missing station with and without a cut. | Default | [continuations.rs](../crates/auto-metro-map/tests/continuations.rs#L115)<br>`cargo test --locked -p auto-metro-map --test continuations a_cut_cannot_hide_an_original_unserved_station -- --exact` |
| A singleton on a truncated service retains two arrow requests with another drawable edge. This checks requests before rendering. | Default | [continuation.rs](../crates/auto-metro-map/src/continuation.rs#L224)<br>`cargo test --locked -p auto-metro-map --lib continuation::tests::cuts_meeting_at_one_stop_keep_both_requests -- --exact` |
| Reordered, repeated cuts preserve the serialized map and the two destinations. | Default | [continuation.rs](../crates/auto-metro-map/src/continuation.rs#L263)<br>`cargo test --locked -p auto-metro-map --lib continuation::tests::reversing_and_repeating_cuts_does_not_duplicate_arrows -- --exact` |
| Two nearby arrows must each belong to the retained station. The moved-tail counterexample exercises measurement independently. | Default | [continuations.rs](../crates/auto-metro-map/tests/continuations.rs#L125)<br>`cargo test --locked -p auto-metro-map --test continuations two_nearby_arrows_point_from_their_own_cut_stations -- --exact` |
| Arrow ownership and coverage alone do not establish clearance of every destination glyph from nearby ink. | Gap | — |

## Layout results and previews

[Layout and preview APIs](design.md#layout-results-and-previews) use
different evidence. A preview can exempt a through crossing only for
distinct services involving a preview-only course.

### Results and input validation

| Rule and evidence | Run | Source and command |
|---|---|---|
| The graph accepts singleton and empty paths alongside a usable route. Removing the only route with an edge yields `Error::Empty`. | Default | [graph.rs](../crates/auto-metro-map/src/graph.rs#L1253)<br>`cargo test --locked -p auto-metro-map --lib graph::tests::keep_singletons_and_coincident_stations_but_no_self_loops -- --exact` |
| Repeating a line ID gives `DuplicateId` at graph construction. | Default | [graph.rs](../crates/auto-metro-map/src/graph.rs#L1266)<br>`cargo test --locked -p auto-metro-map --lib graph::tests::duplicate_lines_are_an_input_error -- --exact` |
| Nonfinite longitude and extreme latitude give `NoLayout`. A repeated station ID gives `DuplicateId`. | Default | [graph.rs](../crates/auto-metro-map/src/graph.rs#L1304)<br>`cargo test --locked -p auto-metro-map --lib graph::tests::invalid_stations_fail_before_geometry -- --exact` |
| `lay_out` reports the offending line and stop in `UnknownStation`. | Default | [pipeline.rs](../crates/auto-metro-map/tests/pipeline.rs#L17)<br>`cargo test --locked -p auto-metro-map --test pipeline an_unknown_station_is_an_error -- --exact` |
| Routing rejects an overfull junction with `NoLayout`. | Default | [tests.rs](../crates/auto-metro-map/src/route/tests.rs#L370)<br>`cargo test --locked -p auto-metro-map --lib route::tests::too_many_tracks_for_eight_directions -- --exact` |
| An unserved stop leaves one missing station in the detailed error. The simple API returns `NoLayout`. This does not rank several rejected drawings. | Default | [lib.rs](../crates/auto-metro-map/src/lib.rs#L524)<br>`cargo test --locked -p auto-metro-map --lib layout_tests::rejected_candidates_keep_the_fault_counts -- --exact` |
| Merged platforms share a `station_of` index. The case checks `line_of`, stopping lines, removal of the internal walk and a clean network measurement with `stations` = 3 and `hops` = 2. | Default | [graph.rs](../crates/auto-metro-map/src/graph.rs#L1287)<br>`cargo test --locked -p auto-metro-map --lib graph::tests::coverage_and_hops_use_the_same_platforms_as_routing -- --exact` |

### Crossing policy and growth

| Rule and evidence | Run | Source and command |
|---|---|---|
| Empty IDs in `measure_preview` give one false crossing. An explicit added ID and legacy `measure_network` with an appended line and stops both give one `added_crossings`, no hard error and four physical stations. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L1215)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::preview_keeps_appended_stops_separate_from_merged_platforms -- --exact` |
| An `added` flag, JSON round trip and track reversal leave two false crossings. An explicit ID on existing stops exempts only its own crossing even with the flag off. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L343)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::added_services_do_not_excuse_unrelated_crossings -- --exact` |
| A bundle with an original service still yields one false crossing and zero added crossings. Graph-only `measure` also keeps it strict. | Default | [quality_tests.rs](../crates/auto-metro-map/src/quality_tests.rs#L1193)<br>`cargo test --locked -p auto-metro-map --lib quality::tests::original_track_in_a_preview_bundle_still_needs_a_real_crossing -- --exact` |
| No isolated negative case here for a legacy appended line serving only old stops, or an old line reaching an appended stop. | Gap | — |
| The self-crossing, tangent and overlap examples above use ordinary measurement. They do not force those faults on an explicitly added service. | Gap | — |
| The original line, track and label arrays remain byte-identical. Existing stations in the result keep their positions while gaining membership. New stops get labels. | Default | [grow_tests.rs](../crates/auto-metro-map/src/grow_tests.rs#L52)<br>`cargo test --locked -p auto-metro-map --lib grow::tests::adds_a_parallel_line_without_mutating_old_content -- --exact` |
| For each available city, 40 previews compare original tracks, labels, lines and links, count added crossings independently and require zero hard faults. Levels above one require blockages. | Default | [grow_tests.rs](../crates/auto-metro-map/src/grow_tests.rs#L989)<br>`cargo test --locked -p auto-metro-map --lib grow::tests::seeded_additions -- --exact` |
| A blocked exit reaches level 5 with blockages and a visible line while the old name stays fixed. This case does not assert a particular hard-error count. | Default | [grow_tests.rs](../crates/auto-metro-map/src/grow_tests.rs#L187)<br>`cargo test --locked -p auto-metro-map --lib grow::tests::keeps_the_old_name_even_when_it_blocks_the_last_exit -- --exact` |
| A failed connection rolls back. Retrying matches the clean map and blockage bytes, including the obstructed interval. | Default | [grow_tests.rs](../crates/auto-metro-map/src/grow_tests.rs#L711)<br>`cargo test --locked -p auto-metro-map --lib grow::tests::retry_after_a_blocked_hop_matches_a_clean_route_and_diagnosis -- --exact` |
| An invisible interval is rejected and visible short intervals retain their endpoints. | Default | [grow_tests.rs](../crates/auto-metro-map/src/grow_tests.rs#L1179)<br>`cargo test --locked -p auto-metro-map --lib grow::tests::a_preview_cannot_lose_a_hop_at_screen_precision -- --exact` |
| The new and original names both render at 0.8. The `pending_label_tiers` list stays empty. | Default | [continuations.rs](../crates/auto-metro-map/tests/continuations.rs#L151)<br>`cargo test --locked -p auto-metro-map --test continuations new_names_inherit_the_existing_size -- --exact` |
| Requires Node and the same revision's release Wasm built with `cargo build --locked --release --target wasm32-unknown-unknown -p auto-metro-map-wasm`. Checks track count, errors and time below 30 ms for sampled additions, without comparing full native bytes. | Ignored | [grow_tests.rs](../crates/auto-metro-map/src/grow_tests.rs#L1227)<br>`cargo test --locked --release -p auto-metro-map --lib grow::tests::wasm_previews -- --exact --ignored --nocapture` |
| `a blocked last exit still draws a line and warns about the compromise` checks level 5, the compromise flag, blockages and the rendered service. | Web | [wasm.mjs](../web/tests/wasm.mjs#L284)<br>`node --experimental-strip-types --test web/tests/wasm.mjs` |

## Determinism

The [shared checksums](../web/tests/layout-checksums.json) require
`chengdu.json`, `london.json`, `tiny.json` and `vienna.json` in `examples/`.
Both [native and Web tests](design.md#checking-changes) fail on missing
files. Repeat, shuffle and noise tests also exercise additional city
files when present.

| Rule and evidence | Run | Source and command |
|---|---|---|
| Native classic, transit and schematic layouts compare full serialized map and SVG checksums with the shared table. Station and track bytes must match across styles. The transit report must be clean and fully labelled. | Default | [determinism.rs](../crates/auto-metro-map/tests/determinism.rs#L77)<br>`cargo test --locked -p auto-metro-map --test determinism matches_shared_checksums -- --exact` |
| `testExample` runs for each bundled example. It compares Wasm map and SVG checksums for all three styles on the four bundled inputs, then repeats layout and rendering with editor settings. This runs in Node, without a browser screenshot comparison. | Web | [wasm.mjs](../web/tests/wasm.mjs#L71)<br>`node --experimental-strip-types --test web/tests/wasm.mjs` |
| Available cities compare transit map and SVG bytes on repeat and across eight simultaneous layouts. | Default | [determinism.rs](../crates/auto-metro-map/tests/determinism.rs#L123)<br>`cargo test --locked -p auto-metro-map --test determinism repeated_and_parallel_layouts_match -- --exact` |
| Shuffling station and line tables with four seeds preserves transit map and SVG bytes and each input-to-map ID on available cities and tiny. | Default | [determinism.rs](../crates/auto-metro-map/tests/determinism.rs#L149)<br>`cargo test --locked -p auto-metro-map --test determinism input_order_does_not_affect_map_or_svg -- --exact` |
| London, Chengdu and Vienna reverse path lists, walking links and link endpoints at natural, 0.72 and 1.78 sizes. Transit map and SVG bytes must match. | Default | [determinism.rs](../crates/auto-metro-map/tests/determinism.rs#L380)<br>`cargo test --locked -p auto-metro-map --test determinism branch_and_walking_link_order_is_canonical -- --exact` |
| No negative assertion here that changing stop order within a path changes the drawing. The repeat and permutation tests do not cover every style and city in the checksum tests. | Gap | — |
| Sixteen seeds per available city perturb coordinates by at most 10⁻⁷ degrees. Identical graph targets require identical map and SVG bytes. Score, bend count and painted aspect changes must stay within 5% across all seeds. | Ignored | [determinism.rs](../crates/auto-metro-map/tests/determinism.rs#L174)<br>`cargo test --locked --release -p auto-metro-map --test determinism small_coordinate_changes -- --exact --ignored --nocapture` |
| Chengdu, London and Vienna are required. For five targets, one jitter seed checks the 5% limits and conditional byte equality. Shuffled inputs and eight concurrent runs must reproduce the map and SVG. Timing includes rendering. | Ignored | [determinism.rs](../crates/auto-metro-map/tests/determinism.rs#L235)<br>`cargo test --locked --release -p auto-metro-map --test determinism paper_layouts -- --exact --ignored --nocapture` |
| The required external fixture names and optional cases are listed in the linked test. Selected seeds and individual coordinate changes check clean, fully named layouts and the 5% bounds, without byte equality. | Ignored + samples | [determinism.rs](../crates/auto-metro-map/tests/determinism.rs#L420)<br>`METRO_FIXTURES="$PWD/world" cargo test --locked --release -p auto-metro-map --test determinism rounding_boundary_quality -- --exact --ignored --nocapture` |

For the noise tests the change is absolute difference divided by the
absolute baseline (at least one for score and bends). A zero bend count
therefore uses one. The aspect denominator is the original aspect.

### Regression reports

| Rule and evidence | Run | Source and command |
|---|---|---|
| Different spread, language or text size separates comparisons. Missing settings can leave the comparison unknown. | Example | [report.rs](../crates/auto-metro-map/examples/report.rs#L886)<br>`cargo test --locked -p auto-metro-map --example report tests::only_matching_settings_are_ranked -- --exact` |
| A failed jitter layout sorts worse than measured values in both directions. A failed middle sample makes the median read failed. | Example | [jitter.rs](../crates/auto-metro-map/examples/jitter.rs#L336)<br>`cargo test --locked -p auto-metro-map --example jitter tests::failures_participate_in_both_ranks -- --exact` |
| A completed hard failure retains its touching-corner count and numeric summary. | Example | [jitter.rs](../crates/auto-metro-map/examples/jitter.rs#L346)<br>`cargo test --locked -p auto-metro-map --example jitter tests::a_completed_map_can_fail_checks_without_losing_its_readings -- --exact` |
| A rejected layout retains the missing-station diagnostic but has no measured report and a failed median. | Example | [jitter.rs](../crates/auto-metro-map/examples/jitter.rs#L356)<br>`cargo test --locked -p auto-metro-map --example jitter tests::rejected_layout_counts_do_not_enter_the_median -- --exact` |
| These summary tests do not check the process exit status for both failure types. | Gap | — |

## Water

The [water design](design.md#water) separates geographic bank and crossing
constraints from placement, clipping and SVG rendering.

| Rule and evidence | Run | Source and command |
|---|---|---|
| Dry network and map JSON omit water. A displaced station keeps its bank after octilinear placement. Clearing water restores map bytes. Both themes place one escaped translation behind the tracks. | Default | [tests.rs](../crates/auto-metro-map/src/water/tests.rs#L176)<br>`cargo test --locked -p auto-metro-map --lib water::tests::change_the_river_bank_without_moving_the_station -- --exact` |
| Touching a track and returning to the same side leaves parity even. Passing through the vertex makes it odd. | Default | [tests.rs](../crates/auto-metro-map/src/water/tests.rs#L5)<br>`cargo test --locked -p auto-metro-map --lib water::tests::touches_are_not_crossings -- --exact` |
| A lake keeps one closed octilinear ring after filtering slivers and invalid rings. Exactly the expected station remains inside. | Default | [tests.rs](../crates/auto-metro-map/src/water/tests.rs#L201)<br>`cargo test --locked -p auto-metro-map --lib water::tests::lake_contains_the_same_station_and_omits_slivers -- --exact` |
| Even-odd containment preserves an island at three sizes. A one-ring budget and an oversized area with a thirteenth ring are rejected. | Default | [water.rs](../crates/auto-metro-map/src/water.rs#L1254)<br>`cargo test --locked -p auto-metro-map --lib water::boundary_tests::an_island_must_survive_filtering_and_the_ring_budget -- --exact` |
| Empty, degenerate, nonfinite and out-of-range rivers, an oversized repeated-point line and a 3 m river produce no water. More than the feature limit yields `LIMIT` (currently six). The repeated points do not isolate the 512-point cap. | Default | [tests.rs](../crates/auto-metro-map/src/water/tests.rs#L312)<br>`cargo test --locked -p auto-metro-map --lib water::tests::reject_bad_input_and_limit_the_background -- --exact` |
| A distant river leaves the opening SVG tag unchanged and emits a rectangular clipping path. | Default | [tests.rs](../crates/auto-metro-map/src/water/tests.rs#L162)<br>`cargo test --locked -p auto-metro-map --lib water::tests::distant_water_does_not_expand_the_canvas -- --exact` |
| Remote ends are trimmed. A detour splits into two nearby reaches and no stations give no visible reach. | Default | [water.rs](../crates/auto-metro-map/src/water.rs#L1310)<br>`cargo test --locked -p auto-metro-map --lib water::boundary_tests::crop_far_ends_and_break_a_detour_between_sparse_stations -- --exact` |
| London and Vienna at 0.62 and 0.72 have one SVG course per river and a single move command per course. | Default | [water.rs](../crates/auto-metro-map/src/water.rs#L1291)<br>`cargo test --locked -p auto-metro-map --lib water::boundary_tests::portrait_rivers_stay_connected_inside_the_page -- --exact` |
| Reads `tools/cache/water-test/` first, falls back to `examples/` and skips unavailable cities. Checks feature counts, octilinear rivers, banks for stations between both sets of ends, service-hop parity, no extra river crossings and one name per river. Removing the water layer restores the dry SVG. Seven placement timings are reported without a speed assertion. | Ignored | [tests.rs](../crates/auto-metro-map/src/water/tests.rs#L13)<br>`cargo test --locked --release -p auto-metro-map --lib water::tests::city_report -- --exact --ignored --nocapture` |
| `water survives import and uses geographical coordinates in the geographic view` checks water in both SVGs, distinct geographic and schematic water and the first source name. It does not compare all coordinates. | Web | [wasm.mjs](../web/tests/wasm.mjs#L269)<br>`node --experimental-strip-types --test web/tests/wasm.mjs` |
| No direct boundary assertions here for exactly 8 m, 32 features, 512 distinct points or the short-reach cutoff. Empty JSON omission alone does not check the absence of an empty SVG group. | Gap | — |
| Bank and parity results do not isolate the spanning tree, endpoint face correction, shortcut cost or channel offsets. The river name tests do not measure all nine candidate gaps, glyph clearance, stroke width or corner radius. | Gap | — |
