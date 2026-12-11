"""The portable §4 generator: pinned vectors a second implementation must match.

These values are the cross-language contract (spec §4). The first was checked
independently with ``printf '1213156946|junction:manticore-junction|0' | sha256sum``.
Change them only together with the spec.
"""

import math

from hvsim.queue import phantom_masses
from hvsim.rng import WORLD_SEED, Stream, draw, uniform_at


def test_world_seed_is_honr():
    assert WORLD_SEED == 1213156946 == int.from_bytes(b"HONR", "big")


def test_draw_vectors():
    assert draw(WORLD_SEED, "junction:manticore-junction", 0) == 8097975921795906543
    assert draw(WORLD_SEED, "ship:1.2.3", 7) == 5520978396038166732


def test_uniform_is_top_53_bits():
    d = draw(WORLD_SEED, "junction:manticore-junction", 0)
    assert uniform_at(WORLD_SEED, "junction:manticore-junction", 0) == (d >> 11) / 2**53


def test_stream_sequence_vectors():
    s = Stream("junction:manticore-junction")
    assert s.uniform() == 0.4389921543573213
    assert s.normal() == -0.5700137674703339  # consumes draws 1 and 2
    assert s.exponential() == 0.013905246027878142
    assert s.n == 4


def test_poisson_vector_and_consumption():
    s = Stream("ship:1.2.3")
    assert s.poisson(3.0) == 2
    assert s.n == 3  # k + 1 uniforms


def test_counter_based_streams_are_independent():
    a = Stream("junction:x")
    a.uniform()
    a.uniform()
    b = Stream("junction:x", n=2)
    assert a.uniform() == b.uniform()
    assert Stream("junction:y").uniform() != Stream("junction:x").uniform()


def test_normal_moments_are_sane():
    s = Stream("test:moments")
    xs = [s.normal() for _ in range(4000)]
    mean = sum(xs) / len(xs)
    var = sum((x - mean) ** 2 for x in xs) / len(xs)
    assert abs(mean) < 0.06
    assert abs(math.sqrt(var) - 1.0) < 0.05


def test_phantom_masses_are_portable_and_reproducible():
    a = phantom_masses(WORLD_SEED, "manticore-junction", "1.2.3", 3.0)
    assert a == phantom_masses(WORLD_SEED, "manticore-junction", "1.2.3", 3.0)
    assert all(m > 0 for m in a)
