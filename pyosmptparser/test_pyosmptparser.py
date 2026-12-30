#!/usr/bin/env python3

from pathlib import Path

import pyosmptparser

import pytest

HERE = Path(__file__).resolve().parent
TEST_PBF = str(HERE / 'test.pbf')
AREAS_PBF = str(HERE.parent / 'tests' / 'areas.pbf')
LINKED_PBF = str(HERE.parent / 'tests' / 'linked.pbf')


def test_version():
    assert pyosmptparser.__version__.count('.') == 2


def _status(report, check):
    return [c['status'] for c in report['checks'] if c['check'] == check][0]


def _warnings(report):
    return [c['check'] for c in report['checks'] if c['status'] == 'warning']


def test_it_works():
    p = pyosmptparser.Parser.new_ptv2(TEST_PBF)
    pts = p.get_public_transports()

    pt1 = [p for p in pts if p.id == 85965][0]
    assert pt1.tags['name'] == 'Trolebus Quitumbe => La Y'
    assert pt1.info['version'] == '231'
    assert pt1.info['timestamp'] == '1577992722'
    assert len(pt1.geometry) == 0
    assert _status(pt1.converter, 'broken') == 'error'
    broken = [i for i in pt1.converter['issues'] if i['check'] == 'broken'][0]
    assert broken['severity'] == 'error' and broken['data']['components'] > 1

    pt2 = [p for p in pts if p.id == 2030162][0]
    assert pt2.tags['name'] == 'B6 Mapasingue Oeste Ida'
    assert pt2.info['version'] == '13'
    assert pt2.info['timestamp'] == '1555013271'
    assert len(pt2.geometry) == 1
    assert _warnings(pt2.converter) == [] and _status(pt2.converter, 'broken') == 'ok'
    lon, lat = pt2.geometry[0][0]
    assert -80.5 < lon < -79.5 and -2.5 < lat < -1.5

    options = {'convert': {'workarounds': {'join_gaps': {'max_gap_m': 1500}}}}
    pts = pyosmptparser.Parser.new_ptv2(TEST_PBF, options=options).get_public_transports()
    pt1 = [p for p in pts if p.id == 85965][0]
    assert len(pt1.geometry) > 0
    assert _warnings(pt1.converter) == ['gaps_joined']


def test_stops_keep_member_order_and_tags():
    p = pyosmptparser.Parser.new_ptv2(TEST_PBF)
    pt = [p for p in p.get_public_transports() if p.id == 85965][0]
    assert len(pt.stops) > 10
    first = pt.stops[0]
    assert first.id == 890878123
    assert isinstance(first.tags, dict)
    assert -79 < first.lon < -78 and -1 < first.lat < 0
    assert 'Node(id=890878123' in repr(first)


def test_num_threads_and_generic_filter():
    pts = pyosmptparser.Parser.new_ptv2(TEST_PBF, 1).get_public_transports()
    assert {pt.id for pt in pts} == {85965, 2030162}

    pts = pyosmptparser.Parser(TEST_PBF, 'route=bus', num_threads=2).get_public_transports()
    assert [pt.id for pt in pts] == [2030162]


def test_missing_file_raises():
    with pytest.raises(FileNotFoundError):
        pyosmptparser.Parser.new_ptv2('does-not-exist.pbf')


def _area(areas, id_type, id):
    return [a for a in areas if a.id_type == id_type and a.id == id][0]


def _has_point(ring, lon, lat):
    return any(abs(x - lon) < 1e-6 and abs(y - lat) < 1e-6 for x, y in ring)


def test_get_areas_builds_multipolygons():
    # areas.pbf: hand made admin areas, see tests/areas.osm in osmptparser
    p = pyosmptparser.Parser.new_aa(AREAS_PBF)
    areas = p.get_areas(150)
    # 3 boundary relations + 1 standalone closed way; the bus route is filtered out
    assert sorted((a.id_type, a.id) for a in areas) == [('r', 100), ('r', 200), ('r', 300), ('w', 6)]

    # outer ring split in two ways given out of member order + one inner ring (hole)
    province = _area(areas, 'r', 100)
    assert province.tags['name'] == 'Province'
    assert province.tags['admin_level'] == '4'
    assert province.info['version'] == '1'
    assert province.status.code == 0
    assert len(province.geometry) == 1            # 1 polygon
    outer, hole = province.geometry[0]            # outer ring + 1 hole
    assert len(outer) == 5 and outer[0] == outer[-1]
    assert _has_point(outer, 0.0, 0.0) and _has_point(outer, 1.0, 1.0)
    assert len(hole) == 5 and hole[0] == hole[-1]
    assert _has_point(hole, 0.4, 0.4) and _has_point(hole, 0.6, 0.6)

    # two closed outer ways -> 2 polygons without holes
    town = _area(areas, 'r', 200)
    assert town.status.code == 0
    assert [len(polygon) for polygon in town.geometry] == [1, 1]

    # outer way that cannot be closed -> broken, no geometry
    broken = _area(areas, 'r', 300)
    assert broken.status.code == 501
    assert broken.status.detail == 'Broken'
    assert broken.geometry == []

    # standalone closed way tagged boundary=administrative
    village = _area(areas, 'w', 6)
    assert village.tags['name'] == 'Village'
    assert village.status.code == 0
    assert len(village.geometry) == 1 and len(village.geometry[0]) == 1
    assert len(village.geometry[0][0]) == 5

    assert repr(province) == 'Area(id=r100, name="Province", status=0)'


def test_get_areas_with_generic_filter_and_num_threads():
    p = pyosmptparser.Parser(AREAS_PBF, 'admin_level=8', num_threads=2)
    assert sorted(a.id for a in p.get_areas(150)) == [200, 300]


def test_node_role():
    p = pyosmptparser.Parser.new_ptv2(AREAS_PBF)
    bus = p.get_public_transports()[0]
    assert bus.id == 400
    assert [(s.id, s.role) for s in bus.stops] == [(61, 'stop')]
    assert repr(bus.stops[0]) == 'Node(id=61, lon=0.5, lat=0.5, role="stop")'

    p = pyosmptparser.Parser.new_ptv2(TEST_PBF)
    pt = [p for p in p.get_public_transports() if p.id == 2030162][0]
    assert {s.role for s in pt.stops} <= {'stop', 'platform', 'stop_exit_only', 'platform_exit_only',
                                          'stop_entry_only', 'platform_entry_only'}


def test_missing_file_raises_for_areas():
    with pytest.raises(FileNotFoundError):
        pyosmptparser.Parser.new_aa('does-not-exist.pbf')


def test_results_are_sorted_by_id_whatever_the_thread_count():
    ids = [(a.id_type, a.id) for a in pyosmptparser.Parser.new_aa(AREAS_PBF, 1).get_areas(150)]
    assert ids == [('r', 100), ('r', 200), ('r', 300), ('w', 6)]
    assert ids == [(a.id_type, a.id) for a in pyosmptparser.Parser.new_aa(AREAS_PBF, 3).get_areas(150)]

    pt_ids = [pt.id for pt in pyosmptparser.Parser.new_ptv2(TEST_PBF, 1).get_public_transports()]
    assert pt_ids == [85965, 2030162]
    assert pt_ids == [pt.id for pt in pyosmptparser.Parser.new_ptv2(TEST_PBF, 4).get_public_transports()]


def test_platform_way_members_are_not_part_of_the_route():
    # areas.pbf: route 400 is a closed ring (ways 1 + 2) plus way 8, a `platform` area
    # beside the road; route 500 lists its ways starting from the middle of the chain
    p = pyosmptparser.Parser.new_ptv2(AREAS_PBF)
    pts = p.get_public_transports()
    assert [pt.id for pt in pts] == [400, 500]

    bus = pts[0]
    assert _warnings(bus.converter) == []
    assert len(bus.geometry) == 1 and len(bus.geometry[0]) == 5
    assert not _has_point(bus.geometry[0], 0.4, 0.0001)
    assert [(s.id, s.role) for s in bus.stops] == [(61, 'stop')]

    out_of_order = pts[1]
    assert _warnings(out_of_order.converter) == ['sorted']
    assert [c['code'] for c in out_of_order.converter['checks'] if c['check'] == 'sorted'] == [101]
    assert len(out_of_order.geometry) == 1 and len(out_of_order.geometry[0]) == 6
    assert _has_point(out_of_order.geometry[0], 0.0, 6.0)
    assert _has_point(out_of_order.geometry[0], 0.5, 6.0)


def test_checker_report():
    pts = pyosmptparser.Parser.new_ptv2(AREAS_PBF).get_public_transports()
    out_of_order = pts[1]
    checker = out_of_order.checker
    assert len(checker['checks']) == 38
    assert {c['category'] for c in checker['checks']} == {'ptv2', 'custom'}
    assert _status(checker, 'required_tags') == 'ok'
    assert _status(checker, 'ways_sorted') == 'error'
    issue = [i for i in checker['issues'] if i['check'] == 'ways_sorted'][0]
    assert issue['group'] == 'ways' and issue['severity'] == 'error'
    assert issue['elements'][0]['type'] == 'way'
    assert len(issue['bbox']) == 4
    assert isinstance(issue['message'], str) and isinstance(issue['data'], dict)


def test_public_transport_set_linked_entities():
    pt_set = pyosmptparser.Parser.new_ptv2(LINKED_PBF).get_public_transport_set()
    assert len(pt_set.routes) > 0
    assert len(pt_set.route_masters) > 0
    assert len(pt_set.stop_areas) > 0
    assert len(pt_set.stations) > 0
    assert len(pt_set.stop_area_groups) > 0
    assert 'PublicTransportSet(' in repr(pt_set)

    rm_ids = {rm.id for rm in pt_set.route_masters}
    sa_ids = {sa.id for sa in pt_set.stop_areas}
    st_keys = {(st.id_type, st.id) for st in pt_set.stations}
    sag_ids = {g.id for g in pt_set.stop_area_groups}

    assert any(r.route_master_ids for r in pt_set.routes)
    assert any(r.stop_area_ids for r in pt_set.routes)
    for r in pt_set.routes:
        assert set(r.route_master_ids) <= rm_ids
        assert set(r.stop_area_ids) <= sa_ids

    for rm in pt_set.route_masters:
        assert len(rm.checker['checks']) == 6
        assert isinstance(rm.tags, dict) and isinstance(rm.info, dict)
        assert all(isinstance(m, pyosmptparser.Member) for m in rm.members)
        assert 'RouteMaster(' in repr(rm)

    for sa in pt_set.stop_areas:
        assert len(sa.checker['checks']) == 7
        assert set(sa.station_ids) <= st_keys
        assert set(sa.stop_area_group_ids) <= sag_ids
        assert 'StopArea(' in repr(sa)

    for st in pt_set.stations:
        assert len(st.checker['checks']) == 4
        assert st.id_type in {'n', 'w', 'r'}
        assert st.geometry_type in {'Point', 'Polygon', 'MultiPolygon', None}
        assert 'Station(' in repr(st)

    for g in pt_set.stop_area_groups:
        assert len(g.checker['checks']) == 4
        assert 'StopAreaGroup(' in repr(g)


def test_options():
    new = pyosmptparser.Parser.new_ptv2
    only_check = new(AREAS_PBF, options={'convert': False}).get_public_transports()[0]
    assert only_check.converter is None and only_check.geometry == []
    assert only_check.checker is not None

    only_convert = new(AREAS_PBF, options='{"check": false}').get_public_transports()[0]
    assert only_convert.checker is None and len(only_convert.geometry) == 1

    off = new(AREAS_PBF, options={'check': {'version_tag': False}}).get_public_transports()[0]
    assert _status(off.checker, 'version_tag') == 'skipped'

    assert new(AREAS_PBF, options={'modes': ['tram']}).get_public_transports() == []

    with pytest.raises(ValueError):
        new(AREAS_PBF, options={'unknown': 1})
    with pytest.raises(ValueError):
        new(AREAS_PBF, options='not json')


def test_reads_osm_xml(tmp_path):
    xml = tmp_path / 'route.osm'
    xml.write_text(
        '<osm version="0.6">'
        '<node id="1" lat="0" lon="0"/><node id="2" lat="0" lon="0.001"/><node id="3" lat="0" lon="0.002"/>'
        '<way id="10"><nd ref="1"/><nd ref="2"/><tag k="highway" v="residential"/></way>'
        '<way id="11"><nd ref="2"/><nd ref="3"/><tag k="highway" v="residential"/></way>'
        '<relation id="20"><member type="way" ref="10" role=""/><member type="way" ref="11" role=""/>'
        '<tag k="type" v="route"/><tag k="route" v="bus"/><tag k="name" v="Bus 1"/></relation>'
        '</osm>')
    pt, = pyosmptparser.Parser.new_ptv2(str(xml)).get_public_transports()
    assert pt.id == 20 and pt.geometry == [[(0.0, 0.0), (0.001, 0.0), (0.002, 0.0)]]
    assert repr(pt) == 'PublicTransport(id=20, name="Bus 1")'


def test_drift_and_strict_2011():
    def area_or_building(options):
        pt_set = pyosmptparser.Parser.new_ptv2(LINKED_PBF, options=options).get_public_transport_set()
        checks = [c for st in pt_set.stations for c in st.checker['checks'] if c['check'] == 'area_or_building']
        return {(c['status'], c.get('drift')) for c in checks}

    # a closed station way is an area without area=yes: the check does not run
    assert ('error', 'contradicted') not in area_or_building(None)
    assert ('skipped', 'contradicted') in area_or_building(None)
    assert ('error', 'contradicted') in area_or_building({'check': {'strict_2011': True}})


def test_lists_are_handed_over_once():
    p = pyosmptparser.Parser.new_ptv2(LINKED_PBF)
    pt_set = p.get_public_transport_set()
    assert repr(pt_set) == repr(p.get_public_transport_set())
    for name in ("routes", "route_masters", "stop_areas", "stations", "stop_area_groups"):
        entities = getattr(pt_set, name)
        assert entities and entities is getattr(pt_set, name)
        for entity in entities:
            for attr in ("stops", "members"):
                if hasattr(entity, attr):
                    assert getattr(entity, attr) is getattr(entity, attr), (name, attr)
            assert entity.tags == entity.tags and entity.checker == entity.checker
    route = pt_set.routes[0]
    assert route.stops and route.geometry == route.geometry
    assert len(pt_set.routes) == int(repr(pt_set).split("routes=")[1].split(",")[0])

    pt = p.get_public_transports()[0]
    assert pt.stops and pt.stops is pt.stops
