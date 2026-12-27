# Drift from the 2011 PTv2 proposal

`osmptparser` checks public transport as it is mapped today. Its base is the approved [Public Transport v2 (PTv2) proposal](https://wiki.openstreetmap.org/w/index.php?title=Proposed_features/Public_Transport&oldid=625726) of 2011, but some of its rules are no longer followed, and a few are now mapped the opposite way. No later proposal was voted to repeal them, so they are not deprecated: practice drifted. This page lists every rule where the checker drifts from the proposal, and the evidence for it.

## What `drift` means

A check or an issue of `category: "ptv2"` has a `drift` when the checker does not apply the 2011 rule as written:

| `drift` | Meaning | By default | With `strict_2011` |
|---|---|---|---|
| *(absent)* | the rule is applied as the proposal wrote it | severity of the proposal | same |
| `relaxed` | not followed in practice: mapping without it is accepted | reported as `info` | severity of the proposal |
| `contradicted` | superseded in practice: mappers and editors do the opposite | not reported | severity of the proposal |

`"check": { "strict_2011": true }` in the options judges by the proposal alone. The `drift` is still in the output, so both views can be shown side by side.

## When a rule drifts

A rule of the proposal is relaxed or contradicted only with at least two of these, each with a link in its entry below:

1. **Data**: [taginfo](https://taginfo.openstreetmap.org/) shows that a large share of the objects are mapped without it.
2. **Editors and validators**: JOSM, iD or another widely used tool does not ask for it, or warns against it.
3. **Documentation or discussion**: the current wiki page, or a thread in the community forum or the tagging list, records the disagreement.

These criteria are the ones of this project, not an OpenStreetMap standard. A mapping style without that evidence is not a drift: the check stays as it is. To propose one, open an issue with the links.

## Entries

| Check | Rule of the proposal | `drift` |
|---|---|---|
| route `name_format` | `name` is `<vehicle type> <ref>: <from> => <to>` | `contradicted` |
| route `recommended_tags` (`name`) | a route has a `name` | `relaxed` |
| route `has_stops` (`stop_positions`) | a route lists its stop positions | `relaxed` |
| stop area `recommended_tags` | a stop area has a `name` and a `ref` | `relaxed` |
| station `area_or_building` | a station way has `area=yes` or `building=*` | `contradicted` |

---

## `name_format` and missing `name` in `recommended_tags` — Descriptive `name` tag on route relations

`name_format` is `contradicted`: a `name` that is not `<vehicle type> <ref>: <from> => <to>` is not reported. A `name` that is written with arrows is still compared with `ref`, `from` and `to`, at `info`, because then the name and the tags say different things. The missing `name` of `recommended_tags` is `relaxed` to `info`. Both for the same reason: routes without an official operator name are increasingly left without a `name` tag, relying on `ref`, `from`, `via`, and `to` instead.

With `strict_2011` the form is asked for, and both are warnings.

### What the PTv2 proposal specified

The approved [PTv2 proposal (`Proposed_features/Public_Transport`, oldid 625726)](https://wiki.openstreetmap.org/w/index.php?title=Proposed_features/Public_Transport&oldid=625726#Route) specified that a route relation's `name` tag should contain a human-readable description of the route in the form:

```
<vehicle type> <reference number>: <from> => <to>
```

For example: `Bus 201: Uitikon Waldegg, Bahnhof => Uitikon, Wängi`.

### Why it drifted

In OpenStreetMap, the `name` tag is reserved for the actual name of a feature — not a constructed description ([Good practice: Don't use name tag to describe things](https://wiki.openstreetmap.org/wiki/Good_practice#Don%27t_use_name_tag_to_describe_things)). Critics point out that:

1. It duplicates structured data already stored in `route`, `ref`, `from`, `via`, and `to`.
2. The `=>` / `→` string rarely appears verbatim on signs or operator materials; it was originally motivated by making relations distinguishable in editor lists ([Tagging for the renderer](https://wiki.openstreetmap.org/wiki/Tagging_for_the_renderer)).
3. Modern editors no longer need it: [iD PR #8276](https://github.com/openstreetmap/iD/pull/8276) (January 2021) updated iD to synthesize display labels directly from `ref`, `from`, and `to`.
4. Descriptive `name` values led [Nominatim to ignore names on route relations](https://lists.openstreetmap.org/pipermail/tagging/2020-March/051810.html).
5. In regions such as the UK and US, operators often give routes genuine proper names (e.g. `Comber Town Service`), which conflict with the `<ref>: <from> => <to>` template.

### Timeline and references

- **2011:** Approved in [Proposed_features/Public_Transport (oldid 625726)](https://wiki.openstreetmap.org/w/index.php?title=Proposed_features/Public_Transport&oldid=625726#Route), though already questioned in [Talk:Proposed features/Public Transport/Archive 2011](https://wiki.openstreetmap.org/wiki/Talk:Proposed_features/Public_Transport/Archive_2011#name_as_%22prose_description%22?).
- **August 2020:** Detailed critique on [Talk:Buses#Bus Route Naming](https://wiki.openstreetmap.org/wiki/Talk:Buses#Bus_Route_Naming) (linking earlier tagging-list discussions from 2016, 2019, and March 2020).
- **January 2021:** [iD PR #8276](https://github.com/openstreetmap/iD/pull/8276) added automatic display names from `ref`/`from`/`to`, removing the main editor-usability rationale.
- **February 2022:** Minh Nguyễn highlighted the controversy inline on [Public_transport (rev 2269502)](https://wiki.openstreetmap.org/w/index.php?title=Public_transport&oldid=2269502) after mappers overlooked the earlier footnote.
- **November 2025:** Following an [OSM Community forum discussion on `from`/`to` vs `name`](https://community.openstreetmap.org/t/removal-of-from-to-tags-in-routes-if-the-name-already-contains-the-values/138323), Mateusz Konieczny wrapped the format in `{{Questioned}}` on [Public_transport (rev 2922205)](https://wiki.openstreetmap.org/w/index.php?title=Public_transport&oldid=2922205).
- **June 2026:** Mateusz Konieczny strengthened the wording on [Tag:route=bus (rev 3048067)](https://wiki.openstreetmap.org/w/index.php?title=Tag:route%3Dbus&oldid=3048067) to describe `<vehicle type> <ref>: <from> => <to>` as invalid and advise removing it, explicitly noting in the edit summary that no new formal proposal was run because the change reflects broad consensus.

### Contributors behind the post-standard consensus

Although no formal OSM proposal vote overturned the 2011 text, the pushback comes from several of the most active governance, software, and documentation maintainers in OpenStreetMap:

- **[Martijn van Exel (`mvexel`)](https://wiki.openstreetmap.org/wiki/User:Mvexel):** OSM contributor since 2007; former member of the OpenStreetMap Foundation Board of Directors (2016–2019) and OpenStreetMap US Board of Directors (2011–2017, 2020–2022); creator and maintainer of MapRoulette; co-organizer of State of the Map conferences. Initiated the 2020 `Talk:Buses#Bus Route Naming` discussion.
- **[Minh Nguyễn (`Minh Nguyen`)](https://wiki.openstreetmap.org/wiki/User:Minh_Nguyen):** OSM Wiki administrator and data administrator; OSM Software Dispute Resolution Panelist; OSM core software development facilitator; former OpenStreetMap US Board member; active contributor to iD and OSM tagging documentation. Documented the multi-year critique, landed the iD display-name improvement ([iD#8276](https://github.com/openstreetmap/iD/pull/8276)), and elevated the warning on the `Public_transport` wiki page.
- **[Mateusz Konieczny (`Mateusz Konieczny`)](https://wiki.openstreetmap.org/wiki/User:Mateusz_Konieczny):** OSM contributor since 2013; OSM Wiki administrator; prolific maintainer of OSM tagging documentation, StreetComplete quests, OSM Carto, and automated QA/validator tools. Added the `{{Questioned}}` notice on `Public_transport` and updated `Tag:route=bus`.
- **[Andrew (`Wynndale`)](https://wiki.openstreetmap.org/wiki/User:Wynndale):** OSM Wiki administrator and long-time UK mapper and tagging mailing-list contributor. Highlighted the downstream Nominatim impact on route relation names.

---

## `has_stops` — Stop positions in the route

Missing stop positions are `relaxed` to `info`. With `strict_2011` it is a warning.

### What the PTv2 proposal specified

The [route section of the proposal](https://wiki.openstreetmap.org/w/index.php?title=Proposed_features/Public_Transport&oldid=625726#Route) lists members with role `stop` as "recommended if available" and says: "Inserting the stop_position is important to know where the vehicle stops."

### Why it drifted

1. **Data**: taginfo counts 1.65 million [`public_transport=stop_position`](https://taginfo.openstreetmap.org/tags/public_transport=stop_position) against 4.27 million [`public_transport=platform`](https://taginfo.openstreetmap.org/tags/public_transport=platform) (December 2026): most stops are mapped without one.
2. **Documentation**: the current [Public transport](https://wiki.openstreetmap.org/wiki/Public_transport) page says "Stop position locations can be derived from the location of the bus stop or platform, and are not necessary", and that in places like Belgium only one object per stop is added to the route. [Tag:public_transport=stop_position](https://wiki.openstreetmap.org/wiki/Tag:public_transport%3Dstop_position) says that next to a `highway=bus_stop` it "adds no information whatsoever" and "can be omitted".

A route with no platforms, or with fewer than 2 stops of any kind, is still a warning.

---

## Stop area `recommended_tags` — `name` and `ref` on a stop area

A stop area with a `name` or a `ref` is identified: the one that is missing is `relaxed` to `info`. With neither it is a warning. Any `ref:*`, like [`ref:IFOPT`](https://wiki.openstreetmap.org/wiki/Key:ref:IFOPT), counts as `ref`. With `strict_2011` each missing one is a warning, and only `ref` itself counts.

### What the PTv2 proposal specified

The [stop area section of the proposal](https://wiki.openstreetmap.org/w/index.php?title=Proposed_features/Public_Transport&oldid=625726#Stop_area) lists both `name` ("The name by which the stop is known") and `ref` ("The reference by which the stop is known") as "recommended".

### Why it drifted

1. **Data**: of the 590,645 [`public_transport=stop_area`](https://taginfo.openstreetmap.org/tags/public_transport=stop_area#combinations) relations in taginfo (December 2026), 97.2% have a `name` and 8.5% have a `ref`: nine out of ten stop areas are identified by their name alone.
2. **Editors**: the [Stop Area preset of JOSM](https://josm.openstreetmap.de/browser/josm/trunk/resources/data/defaultpresets.xml) has `name` as its main field and `ref` under the optional ones.

The evidence is about `ref`. A stop area with a `ref` and no `name` is rare (2.8% have no `name`), and it is reported as `info` for the same reason: a stop known by its number is identified.

---

## `area_or_building` — `area=yes` on a station way

`area_or_building` is `contradicted`: it does not run (its status is `skipped`, reason `contradicted`). With `strict_2011` a station way without `area=yes` or `building=*` is an error. A station way that is not closed is still an error of `closed_outline`.

### What the PTv2 proposal specified

The [station section of the proposal](https://wiki.openstreetmap.org/w/index.php?title=Proposed_features/Public_Transport&oldid=625726#Station) has `area=yes` as "required if yes" when "the station outline is an area and not a building", and maps `amenity=bus_station` tagged as area to `public_transport=station` + `area=yes`.

### Why it drifted

`area=yes` tells an area from a line where a closed way could be either, like a `highway`. A station is never a line, so the tag adds nothing.

1. **Data**: of the 44 thousand ways with [`public_transport=station`](https://taginfo.openstreetmap.org/tags/public_transport=station#combinations), 50% have `building=*` and 4% have `area=yes` (taginfo, December 2026). The rest, about 45%, have neither.
2. **Editors and validators**: JOSM warns "`area=yes` is unnecessary for `amenity`" on a closed way with `amenity=*`, which a bus station with `amenity=bus_station` is, and offers to remove the tag ([unnecessary.mapcss](https://josm.openstreetmap.de/browser/josm/trunk/resources/data/validator/unnecessary.mapcss), JOSM ticket #22338). On a way with `public_transport=station` alone JOSM says nothing.
3. **Discussion**: the objection was already in the 2011 vote ("This is an overuse of the current tag `area`", Pieren, in the [voting section](https://wiki.openstreetmap.org/wiki/Proposal:Public_Transport#Voting)). In December 2026 a mapper who followed the checker and was then warned by JOSM asked [who is at fault](https://community.openstreetmap.org/t/public-transport-station-tag-amenity-bus-station-contradicting-tagging-requirement/151974) in the community forum: the answers were that a closed station way is an area without the tag, and that the checker was misreporting.
