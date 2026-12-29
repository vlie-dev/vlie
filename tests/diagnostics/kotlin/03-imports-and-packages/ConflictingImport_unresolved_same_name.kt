//! verdict: kotlinc 2.4.20 reject h=35499271ef0f83e4 UNRESOLVED_IMPORT@3:8 UNRESOLVED_IMPORT@5:8
//! tests: K03005 unresolved-same-name
import a.Missing
//~^ K03001
import b.Missing
//~^ K03001
