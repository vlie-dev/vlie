fun missingIterable() {
    for (x in ) {
        body()
    }
}

fun missingWhile() {
    do {
        body()
    }
}

fun missingCallableRef() {
    Foo::
}
