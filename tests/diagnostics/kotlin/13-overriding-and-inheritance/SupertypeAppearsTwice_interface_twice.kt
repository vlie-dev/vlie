//! tests: K13018 interface-twice
interface Marker

class Widget : Marker, Marker
                    // ^^^^^^ K13018
