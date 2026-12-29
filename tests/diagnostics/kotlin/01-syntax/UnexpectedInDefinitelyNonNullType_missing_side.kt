//! verdict: kotlinc 2.4.20 reject h=3d25ca377cf0ec22 INCORRECT_RIGHT_COMPONENT_OF_INTERSECTION@2:24 SYNTAX@2:24 SYNTAX@2:24
fun <T> missing(x: T & ) {} //~ K01059 missing-side
