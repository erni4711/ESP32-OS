// Pixeltakt des Displays feiner einstellen.
//
// ESP-IDF teilt den Pixeltakt aus „PLL_F240M“ (480 MHz / 2) – daraus gehen
// 60 oder 80 MHz, nichts dazwischen; die APLL liefert dem DSI-Teil bei
// Chiprevision 1.3 keinen Takt (gemessen, die Anzeige steht). Der Vorteiler
// der 240 MHz ist aber einstellbar, und ausser DSI nutzt sie nur der
// Kamerateil (ISP), den es hier nicht gibt: 480 MHz / 7 = 68,57 MHz.
#include "esp_err.h"
#include "esp_clk_tree.h"
#include "esp_private/periph_ctrl.h"
#include "soc/hp_sys_clkrst_struct.h"

static uint32_t s_hz;

// 480 MHz / teiler als Quelle des Displays; Rückgabe die Frequenz in Hz.
uint32_t esp32os_dsi_takt(uint32_t teiler)
{
    PERIPH_RCC_ATOMIC() {
        HP_SYS_CLKRST.ref_clk_ctrl0.reg_ref_240m_clk_div_num = teiler - 1;
    }
    s_hz = 480000000u / teiler;
    return s_hz;
}

// Der DPI-Treiber rechnet mit fest angenommenen 240 MHz – hier die wirkliche
// Frequenz (Linkeroption --wrap, siehe CMakeLists.txt).
esp_err_t __real_esp_clk_tree_src_get_freq_hz(soc_module_clk_t clk_src, esp_clk_tree_src_freq_precision_t precision, uint32_t *freq_value);
esp_err_t __wrap_esp_clk_tree_src_get_freq_hz(soc_module_clk_t clk_src, esp_clk_tree_src_freq_precision_t precision, uint32_t *freq_value)
{
    if (clk_src == SOC_MOD_CLK_PLL_F240M && s_hz && freq_value) {
        *freq_value = s_hz;
        return ESP_OK;
    }
    return __real_esp_clk_tree_src_get_freq_hz(clk_src, precision, freq_value);
}
