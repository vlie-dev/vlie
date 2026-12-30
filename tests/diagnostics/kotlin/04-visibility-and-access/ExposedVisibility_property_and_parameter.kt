//! verdict: kotlinc 2.4.20 reject h=9d0c494c69f7654a EXPOSED_PARAMETER_TYPE@5:11 EXPOSED_PROPERTY_TYPE@7:9
//! tests: K04001 property-and-parameter
private class Secret

class Api(val token: Secret) {
                  // ^^^^^^ K04001
    val current: Secret = token
              // ^^^^^^ K04001
}
