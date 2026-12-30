//! language-version: 2.1
//! kotlin-compiler: 2.1.10
//! expect: none
//! verdict: kotlinc 2.1.10 accept h=9a0bd5b69cd5f632 FINAL_UPPER_BOUND@24:10
sealed interface Source {
    object File : Source
    object Memory : Source
}

enum class Mode { READ, WRITE }

fun <T : Source> sealed(source: T) {
    when (source) {
        Source.File -> {}
    }
}

fun <T : Mode> enumerated(mode: T) {
    when (mode) {
        Mode.READ -> {}
    }
}

fun <T : Boolean> flag(value: T) {
    when (value) {
        true -> {}
    }
}

fun <T : Mode?> nullable(mode: T) {
    when (mode) {
        Mode.READ -> {}
    }
}

fun <T : Mode?> definite(mode: T & Any) {
    when (mode) {
        Mode.READ -> {}
    }
}

fun <T : Mode?> narrowed(mode: T) {
    if (mode != null) when (mode) {
        Mode.READ -> {}
    }
}

fun <R : Mode, T : R> nested(mode: T) {
    when (mode) {
        Mode.READ -> {}
    }
}

fun <T : Mode> platform(modes: java.util.ArrayList<T>) {
    when (modes.get(0)) {
        Mode.READ -> {}
    }
}

fun <T : Mode> cast(mode: T) {
    if ((mode as Any) is Mode) when (mode) {
        Mode.READ -> {}
    }
}

fun <T> tested(mode: T) {
    if (mode is Mode) when (mode) {
        Mode.READ -> {}
    }
}

interface Other

fun intersection(other: Other) {
    if (other is Source) when (other) {
        Source.File -> {}
    }
}
