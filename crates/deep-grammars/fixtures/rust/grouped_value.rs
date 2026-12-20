fn raw_to_wtf8_bytes(units: &[u16], i: usize) {
    let u = units[i];
    if (0xD800..=0xDBFF).contains(&u)
        && i + 1 < units.len()
        && (0xDC00..=0xDFFF).contains(&units[i + 1])
    {
        g();
    }
}
