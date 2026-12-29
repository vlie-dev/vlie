//! verdict: kotlinc 2.4.20 reject h=33e246a7ca87d96d NON_MEMBER_FUNCTION_NO_BODY@2:1
fun missingTopLevelBody(): Int; //~ K02024 continues-after-missing-body
fun ok(): Int = 1
