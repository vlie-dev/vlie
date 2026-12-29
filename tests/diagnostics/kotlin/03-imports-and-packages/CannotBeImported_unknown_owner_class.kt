//! verdict: kotlinc 2.4.20 reject h=b3dc24fdd74f1dc1 UNRESOLVED_IMPORT@3:8
//! tests: K03003 unknown-owner-class
import a.NoSuchClass.member
//~^ K03001
