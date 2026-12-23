//! language-version: 1.2
interface Api {
    companion object {
        @JvmStatic fun create(): Int = 1 //~ K27012 jvm-annotation-in-interface-companion-below-1-3
        @JvmField val LIMIT = 10 //~ K27012 jvm-annotation-in-interface-companion-below-1-3
    }
}
class Plain {
    companion object {
        @JvmStatic fun create(): Int = 1
        @JvmField val LIMIT = 10
    }
}
