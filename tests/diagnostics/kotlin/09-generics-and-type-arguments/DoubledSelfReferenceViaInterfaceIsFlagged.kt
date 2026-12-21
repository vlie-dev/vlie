interface Base<T>

class Wrapper<T> : Base<Wrapper<Wrapper<T>>>
   // ^^^^^^^ K09017
