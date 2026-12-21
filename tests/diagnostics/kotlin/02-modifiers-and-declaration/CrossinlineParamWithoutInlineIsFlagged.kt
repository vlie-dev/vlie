class Scheduler {
    fun schedule(crossinline task: () -> Unit) {
              // ^^^^^^^^^^^ K02029
        task()
    }
}
