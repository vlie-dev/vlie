//! verdict: kotlinc 2.4.20 reject h=da2a7231e8d06f28 RETURN_NOT_ALLOWED@10:39 RETURN_NOT_ALLOWED@13:47
fun <T> fromList(values: List<T>): T? = values.getOrElse(0) {
    return null
}

fun plain(defaultValue: () -> String?): String? = defaultValue()

inline fun crossed(crossinline defaultValue: () -> String?): String? = defaultValue()

fun invalidPlain(): String? = plain { return null }
//                                    ^^^^^^^^^^^ K19009

fun invalidCrossinline(): String? = crossed { return null }
//                                            ^^^^^^^^^^^ K19009
