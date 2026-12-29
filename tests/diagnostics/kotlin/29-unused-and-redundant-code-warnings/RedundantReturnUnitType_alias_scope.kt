//! options: -Wextra
//! verdict: kotlinc 2.4.20 accept h=6e808ada4687575d REDUNDANT_RETURN_UNIT_TYPE@6:17 REDUNDANT_RETURN_UNIT_TYPE@29:17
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
