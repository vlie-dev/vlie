//! verdict: kotlinc 2.4.20 reject h=a1ee68256891747c UNRESOLVED_REFERENCE@4:9
//! tests: K06006 binary-instance
fun broken(map: java.util.AbstractMap<String, Int>) {
    map.SimpleEntry("a", 1) //~ K06006
}
