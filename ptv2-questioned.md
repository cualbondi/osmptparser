# Questioned PTv2 rules

Some rules in the original approved [Public Transport v2 (PTv2) proposal](https://wiki.openstreetmap.org/w/index.php?title=Proposed_features/Public_Transport&oldid=625726) have been disputed by the OpenStreetMap community after the proposal was approved in 2011.

**What `questioned: true` means in `osmptparser`:**

- The rule **is** in the approved PTv2 proposal (`category: "ptv2"`).
- No subsequent formal OSM proposal has been voted on to repeal or replace it.
- However, a de-facto post-standard consensus has formed outside the formal voting process, backed by prominent long-standing OSM contributors, wiki administrators, and editor maintainers.
- To stay faithful to the PTv2 specification while respecting current OSM practice, `osmptparser` keeps these checks under `category: "ptv2"`, marks them with `"questioned": true` on both the check entry and its issues, and reports them at `info` severity so they do not penalize routes that follow local or post-standard conventions.

---

## `name_format` and missing `name` in `recommended_tags` — Descriptive `name` tag on route relations

Both `name_format` (checking `<vehicle type> <ref>: <from> => <to>`) and the missing-`name` finding in `recommended_tags` are reported at `info` severity with `"questioned": true` for the same reason: routes without an official operator name are increasingly left without a `name` tag, relying on `ref`, `from`, `via`, and `to` instead.

### What the PTv2 proposal specified

The approved [PTv2 proposal (`Proposed_features/Public_Transport`, oldid 625726)](https://wiki.openstreetmap.org/w/index.php?title=Proposed_features/Public_Transport&oldid=625726#Route) specified that a route relation's `name` tag should contain a human-readable description of the route in the form:

```
<vehicle type> <reference number>: <from> => <to>
```

For example: `Bus 201: Uitikon Waldegg, Bahnhof => Uitikon, Wängi`.

### Why it is questioned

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
