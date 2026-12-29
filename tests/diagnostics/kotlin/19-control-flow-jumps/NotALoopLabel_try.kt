//! verdict: kotlinc 2.4.20 reject h=0c3e701619adcb2b NOT_A_LOOP_LABEL@4:22
fun a() {
    guard@ try {
        while (true) break@guard //~ K19005 try
    } finally {
    }
}
