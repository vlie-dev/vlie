class Service {
    fun run() {}
}

class Wrapper(s: Service) : Service by s
                         // ^^^^^^^ K16001
