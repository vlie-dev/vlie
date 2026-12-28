//! verdict: kotlinc 2.4.20 reject h=0adfa07dcbc33e0f UNSAFE_CALL@5:17
fun deadJoin(value: String?, choose: Boolean): Int {
    while (true) { }
    if (choose) { } else { value!! } //~ K20003
    return value.length //~ K12004 dead-join
}
