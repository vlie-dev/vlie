//! tests: K13018 type-alias
interface Marker
typealias Alias = Marker

class Derived : Marker, Alias //~ K13018 type-alias
