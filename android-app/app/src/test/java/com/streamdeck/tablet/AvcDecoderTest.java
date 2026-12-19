package com.streamdeck.tablet;

import static org.junit.Assert.assertArrayEquals;
import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNull;

import java.util.List;
import org.junit.Test;

public class AvcDecoderTest {
    // [bayrak] 4 baytlık SC + SPS, 3 baytlık SC + PPS, 4 baytlık SC + IDR
    private static final byte[] AU = {1,
            0, 0, 0, 1, 0x67, 1, 2,
            0, 0, 1, 0x68, 3,
            0, 0, 0, 1, 0x65, 9, 0, 8};

    @Test
    public void splitsNalsWithMixedStartCodes() {
        List<int[]> n = AvcDecoder.nals(AU, 1);
        assertEquals(3, n.size());
        assertEquals(0x67, AU[n.get(0)[0]]);
        assertEquals(n.get(0)[0] + 3, n.get(0)[1]); // sondaki 00 (4 baytlık SC'nin parçası) atıldı
        assertEquals(0x68, AU[n.get(1)[0]]);
        assertEquals(AU.length, n.get(2)[1]);
    }

    @Test
    public void extractsSpsPps() {
        byte[][] c = AvcDecoder.spsPps(AU, 1);
        assertArrayEquals(new byte[]{0, 0, 0, 1, 0x67, 1, 2}, c[0]);
        assertArrayEquals(new byte[]{0, 0, 0, 1, 0x68, 3}, c[1]);
    }

    @Test
    public void missingPpsGivesNull() {
        assertNull(AvcDecoder.spsPps(new byte[]{0, 0, 0, 1, 0x67, 1, 0, 0, 1, 0x65, 5}, 0));
        assertNull(AvcDecoder.spsPps(new byte[]{1, 2, 3}, 0));
    }
}
