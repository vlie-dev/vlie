open class First

open class Second

interface Trait

class Multi : First(), Second()
                    // ^^^^^^ K13002

class OneClassOneTrait : First(), Trait
