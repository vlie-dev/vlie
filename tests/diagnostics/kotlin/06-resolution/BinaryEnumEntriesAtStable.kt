//! language-version: 2.0
//! expect: none
enum class Source { A }
val library = LazyThreadSafetyMode.entries
val source = Source.entries
