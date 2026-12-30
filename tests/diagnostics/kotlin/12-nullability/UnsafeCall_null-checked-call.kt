//! verdict: kotlinc 2.4.20 accept h=2e85780a4e5c8948
//! tests: K12004 null-checked-call
//! expect: none
fun a(s: String?): Int {
    if (s != null) {
        return s.length
    }
    return 0
}
