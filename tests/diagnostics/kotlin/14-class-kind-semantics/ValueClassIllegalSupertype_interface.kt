//! expect: none
//! tests: K14026 interface
interface Marker

@JvmInline
value class V(val x: Int) : Marker
