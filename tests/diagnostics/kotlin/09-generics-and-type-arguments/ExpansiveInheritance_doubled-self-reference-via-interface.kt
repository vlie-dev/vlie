//! verdict: kotlinc 2.4.20 reject h=7b2e00c0ba659949 EXPANSIVE_INHERITANCE@5:15
//! tests: K09017 doubled-self-reference-via-interface
interface Base<T>

class Wrapper<T> : Base<Wrapper<Wrapper<T>>>
   // ^^^^^^^ K09017
