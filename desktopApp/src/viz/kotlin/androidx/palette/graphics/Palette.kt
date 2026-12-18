// SPDX-License-Identifier: GPL-3.0-or-later
// Desktop stand-in for androidx.palette (the part shared code uses: swatches with HSL and population).
// Same method as the Android library: the bitmap is scaled to about 112 x 112, colours are cut to
// 5 bits per channel, near-black, near-white and skin-like colours are left out, and the rest is
// split by median cut (largest box first) into at most maximumColorCount swatches.
package androidx.palette.graphics

import android.graphics.Bitmap
import java.util.PriorityQueue
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt
import kotlin.math.sqrt

class Palette private constructor(val swatches: List<Swatch>) {

    class Swatch(val rgb: Int, val population: Int) {
        /** hue 0..360, saturation 0..1, lightness 0..1 */
        val hsl: FloatArray by lazy { rgbToHsl((rgb shr 16) and 0xff, (rgb shr 8) and 0xff, rgb and 0xff) }
    }

    class Builder internal constructor(private val bitmap: Bitmap) {
        private var maxColors = 16
        fun maximumColorCount(n: Int) = apply { maxColors = n }
        fun generate(): Palette = Palette(quantize(scaled(bitmap), maxColors))
    }

    companion object {
        fun from(bitmap: Bitmap) = Builder(bitmap)

        private const val AREA = 112 * 112

        private fun scaled(b: Bitmap): Bitmap {
            val area = b.width * b.height
            if (area <= AREA) return b
            val s = sqrt(AREA.toDouble() / area)
            return Bitmap.createScaledBitmap(b, max(1, (b.width * s).roundToInt()), max(1, (b.height * s).roundToInt()), false)
        }

        private fun q5(c: Int) = c shr 3
        private fun pack(r: Int, g: Int, b: Int) = (r shl 10) or (g shl 5) or b
        private fun r5(c: Int) = (c shr 10) and 31
        private fun g5(c: Int) = (c shr 5) and 31
        private fun b5(c: Int) = c and 31
        private fun to8(v: Int) = (v shl 3) or (v shr 2)

        private fun ignored(rgb: Int): Boolean {
            val h = rgbToHsl((rgb shr 16) and 0xff, (rgb shr 8) and 0xff, rgb and 0xff)
            return h[2] <= 0.05f || h[2] >= 0.95f || (h[0] in 10f..37f && h[1] <= 0.82f)
        }

        private fun quantize(b: Bitmap, maxColors: Int): List<Swatch> {
            val px = IntArray(b.width * b.height)
            b.getPixels(px, 0, b.width, 0, 0, b.width, b.height)
            val hist = IntArray(1 shl 15)
            for (p in px) hist[pack(q5((p shr 16) and 0xff), q5((p shr 8) and 0xff), q5(p and 0xff))]++
            val colors = ArrayList<Int>()
            for (c in hist.indices) {
                if (hist[c] == 0) continue
                if (ignored((to8(r5(c)) shl 16) or (to8(g5(c)) shl 8) or to8(b5(c)))) { hist[c] = 0; continue }
                colors += c
            }
            if (colors.isEmpty()) return emptyList()
            if (colors.size <= maxColors) {
                return colors.map { c -> Swatch((to8(r5(c)) shl 16) or (to8(g5(c)) shl 8) or to8(b5(c)), hist[c]) }
            }
            val arr = colors.toIntArray()
            val queue = PriorityQueue<Box>(maxColors, compareByDescending { it.volume })
            queue += Box(arr, hist, 0, arr.size - 1)
            while (queue.size < maxColors) {
                val box = queue.poll() ?: break
                if (!box.canSplit) { queue += box; break }
                val (a, c) = box.split()
                queue += a; queue += c
            }
            return queue.map { it.average() }.filter { !ignored(it.rgb) }
        }

        /** A box of 5-bit colours, colors[lo..hi], kept fitted to what it holds. */
        private class Box(val colors: IntArray, val hist: IntArray, val lo: Int, val hi: Int) {
            var minR = 31; var maxR = 0; var minG = 31; var maxG = 0; var minB = 31; var maxB = 0
            init {
                for (i in lo..hi) {
                    val c = colors[i]
                    minR = min(minR, r5(c)); maxR = max(maxR, r5(c))
                    minG = min(minG, g5(c)); maxG = max(maxG, g5(c))
                    minB = min(minB, b5(c)); maxB = max(maxB, b5(c))
                }
            }
            val volume get() = (maxR - minR + 1) * (maxG - minG + 1) * (maxB - minB + 1)
            val canSplit get() = hi > lo

            fun split(): Pair<Box, Box> {
                val dr = maxR - minR; val dg = maxG - minG; val db = maxB - minB
                val key: (Int) -> Int = when {
                    dr >= dg && dr >= db -> ::r5
                    dg >= dr && dg >= db -> ::g5
                    else -> ::b5
                }
                val sorted = colors.copyOfRange(lo, hi + 1).sortedWith(compareBy(key)).toIntArray()
                System.arraycopy(sorted, 0, colors, lo, sorted.size)
                val total = (lo..hi).sumOf { hist[colors[it]] }
                var acc = 0
                var at = lo
                for (i in lo..hi) {
                    acc += hist[colors[i]]
                    if (acc >= total / 2) { at = i; break }
                }
                at = at.coerceIn(lo, hi - 1)
                return Box(colors, hist, lo, at) to Box(colors, hist, at + 1, hi)
            }

            fun average(): Swatch {
                var r = 0L; var g = 0L; var b = 0L; var n = 0
                for (i in lo..hi) {
                    val c = colors[i]; val k = hist[c]
                    n += k; r += r5(c).toLong() * k; g += g5(c).toLong() * k; b += b5(c).toLong() * k
                }
                val d = max(1, n)
                return Swatch((to8((r / d).toInt()) shl 16) or (to8((g / d).toInt()) shl 8) or to8((b / d).toInt()), n)
            }
        }

        internal fun rgbToHsl(r8: Int, g8: Int, b8: Int): FloatArray {
            val r = r8 / 255f; val g = g8 / 255f; val b = b8 / 255f
            val mx = max(r, max(g, b)); val mn = min(r, min(g, b))
            val d = mx - mn
            val l = (mx + mn) / 2f
            if (d == 0f) return floatArrayOf(0f, 0f, l)
            val h = when (mx) {
                r -> ((g - b) / d) % 6f
                g -> (b - r) / d + 2f
                else -> (r - g) / d + 4f
            }
            val s = d / (1f - abs(2f * l - 1f))
            return floatArrayOf((h * 60f).mod(360f), s.coerceIn(0f, 1f), l)
        }
    }
}
