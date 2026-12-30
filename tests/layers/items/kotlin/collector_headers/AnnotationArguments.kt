@OptIn(Marker::class) fun simple() {}
@OptIn(a.b.Marker::class) fun qualified() {}
@Suppress("unused") fun stringArgument() {}
@OptIn(A::class, B::class) fun multiple() {}
@OptIn(markerClass = Marker::class) fun named() {}
@RequiresOptIn(level = ERROR) fun bareConstant() {}
@RequiresOptIn(level = RequiresOptIn.Level.ERROR) fun qualifiedConstant() {}
@RequiresOptIn(RequiresOptIn.Level.WARNING) fun positionalConstant() {}
@RequiresOptIn(level = someFunc()) fun callArgument() {}

@RequiresOptIn annotation class Unstable
annotation class Tag
@RequiresOptIn class NotAnAnnotation
