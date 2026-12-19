package com.streamdeck.tablet;

import static org.junit.Assert.*;

import org.junit.Test;

public class PcStatusTest {
    @org.junit.Before
    public void locale() {
        java.util.Locale.setDefault(java.util.Locale.US);
    }

    @Test
    public void fmtTime() {
        assertEquals("1:03", PcStatus.fmtTime(63.2));
        assertEquals("1:02:05", PcStatus.fmtTime(3725));
        assertEquals("0:00", PcStatus.fmtTime(0));
        assertEquals("--:--", PcStatus.fmtTime(Double.NaN));
    }

    @Test
    public void fmtRate() {
        assertEquals("120 KB/s", PcStatus.fmtRate(120.3));
        assertEquals("1.5 MB/s", PcStatus.fmtRate(1536));
        assertEquals("—", PcStatus.fmtRate(Double.NaN));
    }

    @Test
    public void parseFull() {
        PcStatus s = PcStatus.parse("{\"cpu\":12.5,\"ram\":41.0,\"temp\":null,\"media\":"
                + "{\"title\":\"T\",\"artist\":null,\"status\":\"Playing\",\"pos\":63.2,\"len\":215.0}}");
        assertEquals(12.5, s.cpu, 0);
        assertTrue(Double.isNaN(s.temp));
        assertTrue(Double.isNaN(s.gpu));
        assertTrue(s.hasMedia && s.playing());
        assertEquals("T", s.title);
        assertNull(s.artist);
        assertEquals(215.0, s.len, 0);
    }

    @Test
    public void parseNoMediaAndBad() {
        assertFalse(PcStatus.parse("{\"cpu\":1,\"media\":null}").hasMedia);
        assertNull(PcStatus.parse("bozuk"));
    }
}
