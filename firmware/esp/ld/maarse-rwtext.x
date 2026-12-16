/* Copy of esp-hal 1.2.2's rwtext.x for the ESP32-S3, with the changes described in README.md. */

.rwtext : ALIGN(4)
{
  . = ALIGN (4);

  _rwtext_start = .;

  /* Keep each object's literal pool adjacent to its code (see comment in `text.x`). */
  *(.rwtext.literal .rwtext .rwtext.literal.* .rwtext.*)
  /* unconditionally add patched SPI-flash ROM functions (from esp-rom-sys) - the linker is still happy if there are none */
  *:esp_rom_spiflash.*(.literal .text .literal.* .text.*)


  . = ALIGN(4);
} > RWTEXT

.rwtext.wifi :
{
  . = ALIGN(4);
  *( .phyiram  .phyiram.*)
  *( .iram1  .iram1.*)
  *( .coexiram.* )
  *( .high_perf_code_iram* )
  *( .coexsleepiram* )
  *( .wifiorslpiram* )
  *( .isr_iram* )
  *( .conn_iram* )
  *( .sleep_iram* )
  . = ALIGN(4);

  _rwtext_end = .;
  _rwtext_len = . - ORIGIN(RWTEXT);
} > RWTEXT
