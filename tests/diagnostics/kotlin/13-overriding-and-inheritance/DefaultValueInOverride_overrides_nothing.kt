//! tests: K13011 overrides-nothing
class Standalone {
    override fun ghost(x: Int = 1) {} //~ K13003
}
