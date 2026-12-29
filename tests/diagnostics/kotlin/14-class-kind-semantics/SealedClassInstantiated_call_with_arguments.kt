fun make() {
    val e = Event(1)
         // ^^^^^^^^ K14032 call-with-arguments
}

sealed class Event(val id: Int)
