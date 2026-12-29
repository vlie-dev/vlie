//! language-version: 2.3
//! verdict: kotlinc 2.4.20 reject h=2009dcf76671f5a3 RETURN_IN_FUNCTION_WITH_EXPRESSION_BODY_AND_IMPLICIT_TYPE@3:41 RETURN_IN_FUNCTION_WITH_EXPRESSION_BODY_AND_IMPLICIT_TYPE@4:57
fun implicit(flag: Boolean) = if (flag) return else Unit //~ K20002 implicit-type
fun String.implicitExtension(flag: Boolean) = if (flag) return else Unit //~ K20002 implicit-type
