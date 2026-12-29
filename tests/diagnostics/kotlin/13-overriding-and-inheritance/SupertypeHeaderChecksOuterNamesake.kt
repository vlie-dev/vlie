enum class Marker { FIRST }

class Uses : Marker {
//           ^^^^^^ K13015 supertype-beside-nested-namesake
    interface Marker
}
