//! tests: K24004 binary-supertype
//! verdict: kotlinc 2.4.20 reject h=ca1ee6dc9b8deb67 SUPERTYPE_INITIALIZED_WITHOUT_PRIMARY_CONSTRUCTOR@3:11
class D : java.util.ArrayList<String>() {
    constructor(n: Int) : super(n)
    //~^^ K24004 binary-supertype
}
