//! tests: K13005 binary
//! verdict: kotlinc 2.4.20 reject h=b50dbe91373c3f99 ABSTRACT_MEMBER_NOT_IMPLEMENTED@12:1 NOTHING_TO_OVERRIDE@14:5 RETURN_TYPE_MISMATCH_ON_OVERRIDE@19:30 RETURN_TYPE_MISMATCH_ON_OVERRIDE@28:26
// A class-path supertype's members take the arguments the class gives it.
class ByLength : java.util.Comparator<String> {
    override fun compare(a: String, b: String): Int = a.length - b.length
}

class Version(val major: Int) : Comparable<Version> {
    override fun compareTo(other: Version): Int = major - other.major
}

class Wrong : Comparable<String> {
//    ^^^^^ K13005
    override fun compareTo(other: Int): Int = other
    //           ^^^^^^^^^ K13003
}

object Names : Iterable<String> {
    override fun iterator(): Iterator<Int> = TODO()
    //           ^^^^^^^^ K13007
}

abstract class Task : java.util.concurrent.Callable<String> {
    abstract override fun call(): String
}

class Counted : Task() {
    override fun call(): Int = 1
    //           ^^^^ K13007
}
