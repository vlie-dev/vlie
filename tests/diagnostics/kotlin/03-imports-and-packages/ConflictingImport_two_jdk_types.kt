//! verdict: kotlinc 2.4.20 reject h=18fad8bb3e71ffb7 CONFLICTING_IMPORT@2:18 CONFLICTING_IMPORT@3:17
import java.util.Date
import java.sql.Date
//~^ K03005 two-jdk-types
