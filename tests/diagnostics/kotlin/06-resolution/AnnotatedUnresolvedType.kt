@Target(AnnotationTarget.TYPE)
annotation class Mark
fun missing(x: @Mark Missing) {} //~ K06001
