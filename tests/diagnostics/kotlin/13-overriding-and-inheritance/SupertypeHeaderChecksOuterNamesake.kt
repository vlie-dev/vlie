//! verdict: kotlinc 2.4.20 reject h=e11b110a92279282 FINAL_SUPERTYPE@4:14
enum class Marker { FIRST }

class Uses : Marker {
//           ^^^^^^ K13016 supertype-beside-nested-namesake
    interface Marker
}
