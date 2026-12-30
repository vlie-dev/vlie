//! verdict: kotlinc 2.4.20 reject h=cc25adca50eb8d8c UNRESOLVED_REFERENCE@9:15 UNRESOLVED_REFERENCE@12:18
//! varies: context parameter with declaration and type annotations
@Target(AnnotationTarget.VALUE_PARAMETER)
annotation class P

@Target(AnnotationTarget.TYPE)
annotation class A

context(@P x: Missing2) //~ K06001
fun unresolvedContext() {}

context(@P x: @A Missing2B) //~ K06001
fun unresolvedAnnotatedContext() {}
