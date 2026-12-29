//! tests: K13003 binary
//! tests: K13004 binary
//! tests: K13010 binary
//! verdict: kotlinc 2.4.20 reject h=b7792264e689bac5 NOTHING_TO_OVERRIDE@7:5 NOTHING_TO_OVERRIDE@12:5 OVERRIDING_FINAL_MEMBER@17:5 NON_SUSPEND_OVERRIDDEN_BY_SUSPEND@22:26
// The final, suspend and default-value rules read class-path members too.
class Lookup : java.util.ArrayList<String>() {
    override fun size2(): Int = 0
    //           ^^^^^ K13003
}

class Waiter : Thread() {
    override fun isInterrupted2() {}
    //           ^^^^^^^^^^^^^^ K13003
}

class Alive : Thread() {
    override fun join() {}
    //           ^^^^ K13004
}

class Suspended : Runnable {
    override suspend fun run() {}
    //                   ^^^ K13010
}
