//! expect: none
private class Hidden

private fun usesHidden(h: Hidden): Hidden = h

internal class ModuleType

internal fun usesModule(m: ModuleType): ModuleType = m

class Public

fun usesPublic(p: Public): Public = p
