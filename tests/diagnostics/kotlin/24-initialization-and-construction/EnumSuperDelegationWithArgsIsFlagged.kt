enum class Planet(val mass: Double) {
    EARTH(5.97e24);

    constructor(m: Double, scale: Double) : super(m * scale) {}
                                         // ^^^^^^^^^^^^^^^^ K24003
}
