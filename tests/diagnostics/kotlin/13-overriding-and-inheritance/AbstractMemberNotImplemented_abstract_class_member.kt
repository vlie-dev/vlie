//! tests: K13005 abstract-class-member
abstract class Task {
    abstract fun run()
}

class NoopTask : Task()
   // ^^^^^^^^ K13005
