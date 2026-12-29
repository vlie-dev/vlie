//! tests: K16001 final-class
class Service {
    fun run() {}
}

class Wrapper(s: Service) : Service by s
                         // ^^^^^^^ K16001
                         // ^^^^^^^ K13016
