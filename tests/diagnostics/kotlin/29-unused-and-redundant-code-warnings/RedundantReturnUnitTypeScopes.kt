//! options: -Wextra
class First {
    typealias Result = Unit

    fun unit(): Result { //~ K29005 alias-scope
    }
}

class Second {
    typealias Result = Int

    fun int(): Result {
        return 1
    }
}

class Third {
    typealias Result = Int

    fun int(): Result {
        return 1
    }
}

class Fourth {
    typealias Result = Unit

    fun unit(): Result { //~ K29005 alias-scope
    }
}
