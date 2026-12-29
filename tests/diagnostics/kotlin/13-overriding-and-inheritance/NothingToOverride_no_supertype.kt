//! tests: K13003 no-supertype
class Standalone {
    override fun ghost() {}
              // ^^^^^ K13003
}
