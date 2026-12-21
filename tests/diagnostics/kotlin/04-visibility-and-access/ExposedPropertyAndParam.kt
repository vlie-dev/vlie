private class Secret

class Api(val token: Secret) {
                  // ^^^^^^ K04001
    val current: Secret = token
              // ^^^^^^ K04001
}
