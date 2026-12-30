val named = fun name(): Int = 1
val plain = fun String.(): Int = 1
val qualified = fun kotlin.String.(): Int = 1
val parenthesized = fun (Int).(y: Int): Int = y
val nullable = fun String?.(): Int = 1
val function = fun ((Int) -> Int).(): Int = 1
