//! verdict: kotlinc 2.4.20 accept h=7d08a12278954a02
//! tests: K06006 binary-class-qualifier
//! expect: none
fun entry(): java.util.AbstractMap.SimpleEntry<String, Int> =
    java.util.AbstractMap.SimpleEntry("a", 1)
