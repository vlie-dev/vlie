@Target(AnnotationTarget.FIELD)
annotation class Decl
@Target(AnnotationTarget.TYPE)
annotation class Use

val plain: List<Int>
    @Decl /* before field */ field: MutableList<Int> = mutableListOf()

val typed: List<Int>
    @Decl field: @Use MutableList<Int> = mutableListOf()
