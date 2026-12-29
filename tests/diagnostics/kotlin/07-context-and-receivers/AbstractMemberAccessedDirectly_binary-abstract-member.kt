//! verdict: kotlinc 2.4.20 reject h=1d4df2f5f9077cbf ABSTRACT_SUPER_CALL@4:38
//! tests: K07005 binary-abstract-member
class Derived : java.io.InputStream() {
    override fun read(): Int = super.read() //~ K07005
}
