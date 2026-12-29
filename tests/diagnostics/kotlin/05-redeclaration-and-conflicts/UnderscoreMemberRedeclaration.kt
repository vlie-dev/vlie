//! options: -Xreturn-value-checker=full
//! verdict: kotlinc 2.4.20 reject h=bc6e091d3de35d1f REDECLARATION@5:9 UNDERSCORE_IS_RESERVED@5:9 REDECLARATION@7:9 UNDERSCORE_IS_RESERVED@7:9
// A class member spelled `_` keeps that name.
class Box {
    val _ = 1
//      ^ K05001 underscore-member-property
    val _ = 2
//      ^ K05001 underscore-member-property
}
