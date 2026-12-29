//! tests: K16006 jdk-delegate
//! tests: K16007 jdk-delegate
class Holder {
    val member by java.util.ArrayList<String>() //~ K16007
}

fun use() {
    val local by java.util.ArrayList<String>() //~ K16006
}
