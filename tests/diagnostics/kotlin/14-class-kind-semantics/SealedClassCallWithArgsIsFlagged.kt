fun make() {
    val e = Event(1)
         // ^^^^^^^^ K14032
}

sealed class Event(val id: Int)
