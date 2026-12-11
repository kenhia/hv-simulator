"""Portable counter-based random streams — the generator of spec §4.

``docs/design/event-model-and-junction-queue.md`` §4 fixes this construction so
that a draw is a pure function of ``(world_seed, stream, n)`` and can be
reproduced bit-for-bit in any language (the Rust port implements the same five
lines). Nothing here depends on CPython's ``random`` module.

::

    draw n     : u64 = first 8 bytes, big-endian, of SHA-256("{world_seed}|{stream}|{n}")
    uniform    : f64 = (draw >> 11) * 2^-53                       -- [0, 1)
    normal     : Box-Muller on uniforms n, n+1 (consumes 2)       -- cos branch only
    exponential: -ln(1 - uniform)

``world_seed`` is formatted as a decimal integer, ``n`` likewise.
"""

from __future__ import annotations

import hashlib
import math
from dataclasses import dataclass

WORLD_SEED = 0x484F4E52  # "HONR" — the default world seed (spec §4)

_TWO_POW_MINUS_53 = 2.0**-53


def draw(world_seed: int, stream: str, n: int) -> int:
    """The ``n``-th raw u64 of ``stream``: first 8 bytes (big-endian) of the SHA-256."""
    digest = hashlib.sha256(f"{world_seed}|{stream}|{n}".encode()).digest()
    return int.from_bytes(digest[:8], "big")


def uniform_at(world_seed: int, stream: str, n: int) -> float:
    """Uniform in ``[0, 1)`` from draw ``n``: the top 53 bits scaled by ``2^-53``."""
    return (draw(world_seed, stream, n) >> 11) * _TWO_POW_MINUS_53


@dataclass
class Stream:
    """One named stream with its counter. Each draw increments ``n``.

    The counter is the only state; two ``Stream`` objects with the same
    ``(world_seed, name, n)`` produce the same sequence.
    """

    name: str
    world_seed: int = WORLD_SEED
    n: int = 0

    def next_u64(self) -> int:
        value = draw(self.world_seed, self.name, self.n)
        self.n += 1
        return value

    def uniform(self) -> float:
        """Uniform in ``[0, 1)``; consumes one draw."""
        value = uniform_at(self.world_seed, self.name, self.n)
        self.n += 1
        return value

    def normal(self, mu: float = 0.0, sigma: float = 1.0) -> float:
        """Standard Box-Muller, cos branch only; consumes two draws (n, n+1).

        ``u1`` is mapped to ``1 - u1`` so the log argument is in ``(0, 1]``.
        """
        u1 = self.uniform()
        u2 = self.uniform()
        z = math.sqrt(-2.0 * math.log(1.0 - u1)) * math.cos(2.0 * math.pi * u2)
        return mu + sigma * z

    def exponential(self) -> float:
        """Exponential with rate 1: ``-ln(1 - uniform)``; consumes one draw."""
        return -math.log(1.0 - self.uniform())

    def poisson(self, mean: float) -> int:
        """Knuth's multiplicative Poisson draw (small means); consumes k+1 draws."""
        if mean <= 0.0:
            return 0
        target = math.exp(-mean)
        k, p = 0, 1.0
        while True:
            p *= self.uniform()
            if p <= target:
                return k
            k += 1
