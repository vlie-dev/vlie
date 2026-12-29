//! tests: K13011 binary
class Ordering : Comparator<String> {
    override fun compare(a: String, b: String = ""): Int = 0 //~ K13011 binary
}
