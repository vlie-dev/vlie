//! verdict: kotlinc 2.4.20 reject h=4469b3a92dc396fc EXPOSED_FUNCTION_RETURN_TYPE@5:5 EXPOSED_PARAMETER_TYPE@5:10
//! tests: K04001 return-and-parameter
private class Hidden

fun leak(h: Hidden): Hidden = h
         // ^^^^^^ K04001
                  // ^^^^^^ K04001
