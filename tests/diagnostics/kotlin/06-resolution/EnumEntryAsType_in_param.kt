//! verdict: kotlinc 2.4.20 reject h=12a57186c703e6a2 ENUM_ENTRY_AS_TYPE@5:20
//! tests: K06003 in-param
enum class Color { RED, GREEN }

fun paint(c: Color.RED) {}
                // ^^^ K06003
