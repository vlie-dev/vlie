//! verdict: kotlinc 2.4.20 accept h=ca0dd135f62b517b
//! tests: K06004 bare-constructor-call-same-file
//! expect: none
class Plain

fun caller() {
    Plain()
}
