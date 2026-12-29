//! verdict: kotlinc 2.4.20 reject h=027bd8f287d93f24 UNRESOLVED_REFERENCE@5:5
//! tests: K06008 unknown-receiver
//! tests: K06011 unknown-receiver
fun call() {
    missing().compute() //~ K06004
}
