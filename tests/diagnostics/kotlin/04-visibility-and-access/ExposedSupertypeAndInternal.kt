private interface Marker

class Tagged : Marker
            // ^^^^^^ K04001

internal class ModuleOnly

fun expose(m: ModuleOnly): ModuleOnly = m
           // ^^^^^^^^^^ K04001
                        // ^^^^^^^^^^ K04001
