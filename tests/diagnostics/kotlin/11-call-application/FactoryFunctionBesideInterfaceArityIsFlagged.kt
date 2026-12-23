package p

interface Shape

fun Shape(side: Int): Shape = object : Shape {}

fun wrong(): Shape = Shape(1, 2)
//~^ K11002
