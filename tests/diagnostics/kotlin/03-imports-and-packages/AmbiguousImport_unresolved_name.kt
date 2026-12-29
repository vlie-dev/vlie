//! verdict: kotlinc 2.4.20 reject h=8566649fb4f7258a UNRESOLVED_IMPORT@3:8
//! tests: K03007 unresolved-name
import a.Missing
//~^ K03001
