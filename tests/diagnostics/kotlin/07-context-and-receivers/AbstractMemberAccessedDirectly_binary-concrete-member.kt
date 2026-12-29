//! verdict: kotlinc 2.4.20 accept h=0b02caff1595ef6e
//! tests: K07005 binary-concrete-member
//! expect: none
class Derived : java.util.ArrayList<String>() {
    override fun clear() { super.clear() }
}
