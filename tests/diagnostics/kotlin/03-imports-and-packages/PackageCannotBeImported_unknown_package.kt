//! verdict: kotlinc 2.4.20 reject h=6ebbf9a49cd8e0e0 UNRESOLVED_IMPORT@3:8
//! tests: K03002 unknown-package
import no.such.pkg
//~^ K03001
