// Build-time patch shared by native and WASI s7 compilation.
pub(crate) fn patch_utf8_string_printer(mut source: String) -> String {
    fn replace_exact(source: String, label: &str, old: &str, new: &str) -> String {
        assert_eq!(source.matches(old).count(), 1, "s7 patch anchor {label:?} drift");
        source.replacen(old, new, 1)
    }
    source = replace_exact(
        source,
        "UTF-8 string printer sequence",
        r#"  for (pcur = (const uint8_t *)p; pcur < pend; pcur++)
    if (slashify_table[*pcur])"#,
        r#"  for (pcur = (const uint8_t *)p; pcur < pend; pcur++)
    {
      /* Keep valid UTF-8 runs intact: C1 byte escaping must not split a character. */
      uint8_t lead = *pcur;
      int width = ((lead >= 0xc2) && (lead <= 0xdf)) ? 2 :
                  (((lead >= 0xe0) && (lead <= 0xef)) ? 3 :
                   (((lead >= 0xf0) && (lead <= 0xf4)) ? 4 : 0));
      if ((width > 0) && ((pend - pcur) >= width))
        {
          bool valid = true;
          for (int i = 1; i < width; i++)
            if ((pcur[i] & 0xc0) != 0x80) valid = false;
          if (((lead == 0xe0) && (pcur[1] < 0xa0)) ||
              ((lead == 0xed) && (pcur[1] >= 0xa0)) ||
              ((lead == 0xf0) && (pcur[1] < 0x90)) ||
              ((lead == 0xf4) && (pcur[1] >= 0x90))) valid = false;
          if (valid)
            {
              pcur += width - 1;
              continue;
            }
        }
      if (slashify_table[*pcur])"#,
    );
    source = replace_exact(
        source,
        "UTF-8 string printer loop end",
        r#"	    break;
	  }}
  if (!pstart)"#,
        r#"	    break;
	  }}
    }
  if (!pstart)"#,
    );

    source
}
