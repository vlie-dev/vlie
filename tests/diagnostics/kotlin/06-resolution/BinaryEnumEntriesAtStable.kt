//! language-version: 1.9
//! expect: none
enum class Source { A }
val library = LazyThreadSafetyMode.entries
val source = Source.entries
