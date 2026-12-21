abstract class Task {
    abstract fun run()
}

class NoopTask : Task()
   // ^^^^^^^^ K13005
