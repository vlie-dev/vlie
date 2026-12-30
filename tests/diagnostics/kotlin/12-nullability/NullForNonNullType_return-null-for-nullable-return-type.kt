//! verdict: kotlinc 2.5.0 accept h=c323a97fa04cedd8
//! tests: K12002 return-null-for-nullable-return-type
//! expect: none
fun f(): String? {
    return null
}
