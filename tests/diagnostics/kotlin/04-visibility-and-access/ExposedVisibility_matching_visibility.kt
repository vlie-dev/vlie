//! verdict: kotlinc 2.4.20 accept h=4d9c501f8724fa57
//! tests: K04001 matching-visibility
//! expect: none
private class Hidden

private fun usesHidden(h: Hidden): Hidden = h

internal class ModuleType

internal fun usesModule(m: ModuleType): ModuleType = m

class Public

fun usesPublic(p: Public): Public = p
