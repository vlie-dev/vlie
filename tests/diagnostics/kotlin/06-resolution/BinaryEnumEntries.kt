//! verdict: kotlinc 2.4.20 reject h=db851988c9e5502c UNRESOLVED_REFERENCE@7:36
import kotlin.LazyThreadSafetyMode

val entries = LazyThreadSafetyMode.entries
val values = LazyThreadSafetyMode.values()

val missing = LazyThreadSafetyMode.entriez //~ K06004
