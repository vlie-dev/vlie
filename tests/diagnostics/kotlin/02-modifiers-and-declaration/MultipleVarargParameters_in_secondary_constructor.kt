//! verdict: kotlinc 2.4.20 reject h=662f72d851a7369b MULTIPLE_VARARG_PARAMETERS@3:17 MULTIPLE_VARARG_PARAMETERS@3:33
class C {
    constructor(vararg xs: Int, vararg ys: String)
                             // ^^^^^^^^^^^^^^^^^ K02023 in-secondary-constructor
}
