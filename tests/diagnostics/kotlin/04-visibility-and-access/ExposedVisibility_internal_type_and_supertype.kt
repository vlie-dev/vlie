//! tests: K04001 internal-type-and-supertype
//! verdict: kotlinc 2.4.20 reject h=d6b49c847f11b286 EXPOSED_SUPER_CLASS@5:16 EXPOSED_FUNCTION_RETURN_TYPE@10:5 EXPOSED_PARAMETER_TYPE@10:12
private open class Marker

class Tagged : Marker()
            // ^^^^^^ K04001

internal class ModuleOnly

fun expose(m: ModuleOnly): ModuleOnly = m
           // ^^^^^^^^^^ K04001
                        // ^^^^^^^^^^ K04001
