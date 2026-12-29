//! verdict: kotlinc 2.4.20 reject h=8999e2dc33bd7672 ILLEGAL_DECLARATION_IN_WHEN_SUBJECT@2:34 VARIABLE_WITH_NO_TYPE_NO_INITIALIZER@2:38 ILLEGAL_DECLARATION_IN_WHEN_SUBJECT@7:44 ILLEGAL_DECLARATION_IN_WHEN_SUBJECT@11:48 ILLEGAL_DECLARATION_IN_WHEN_SUBJECT@15:29 ILLEGAL_DECLARATION_IN_WHEN_SUBJECT@19:38 ILLEGAL_DECLARATION_IN_WHEN_SUBJECT@23:30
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
