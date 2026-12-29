fun negativeElse(x: CharSequence?): Int {
    if (x is String) {
        return x.length
    } else {
        return x.length //~ K12004 else-stays-nullable
    }
}

fun negativeExit(x: CharSequence?) {
    if (x is String) return
    x.length //~ K12004 exit-stays-nullable
}

fun negated(x: Any?): Int {
    if (x !is String) return 0
    return x.length
}

open class Message
class Failure(val code: Int) : Message()

fun failureCode(message: Message): Int {
    if (message is Failure) {
        return message.code
    } else {
        return message.code //~ K06004 excluded-subclass-member
    }
}
