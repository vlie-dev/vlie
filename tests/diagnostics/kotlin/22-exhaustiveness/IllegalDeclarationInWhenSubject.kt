//! language-version: 2.1
//! verdict: kotlinc 2.4.21 reject h=54a3b8afa1a031af ILLEGAL_DECLARATION_IN_WHEN_SUBJECT@3:34 VARIABLE_WITH_NO_TYPE_NO_INITIALIZER@3:38 ILLEGAL_DECLARATION_IN_WHEN_SUBJECT@8:44 ILLEGAL_DECLARATION_IN_WHEN_SUBJECT@12:48 ILLEGAL_DECLARATION_IN_WHEN_SUBJECT@16:29 ILLEGAL_DECLARATION_IN_WHEN_SUBJECT@20:38 ILLEGAL_DECLARATION_IN_WHEN_SUBJECT@24:30
fun noInitializer(): Int = when (val x) { //~ K22005 subject-without-initializer
    //~^ K02026
    else -> 1
}

fun typedWithoutInitializer(): Int = when (val x: Int) { //~ K22005 subject-without-initializer
    else -> 1
}

fun annotatedWithoutInitializer(): Int = when (@Suppress("unused") val x: Int) { //~ K22005 subject-without-initializer
    else -> 1
}

fun variable(): Int = when (var x = 1) { //~ K22005 mutable-subject
    else -> 1
}

fun annotatedVariable(): Int = when (@Suppress("unused") var x = 1) { //~ K22005 mutable-subject
    else -> 1
}

fun delegated(): Int = when (val x: Int by lazy { 1 }) { //~ K22005 delegated-subject
    else -> 1
}

fun kept(): Int = noInitializer() + delegated()
