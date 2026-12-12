package com.aeterna.lyra;

import android.app.Activity;
import android.os.Bundle;
import android.widget.TextView;

public class MainActivity extends Activity {
    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        TextView tv = new TextView(this);
        tv.setPadding(48, 80, 48, 48);
        tv.setTextSize(16);
        tv.setText(
            "Aeterna Lyra 2.0 (OEX Chess Engine)\n\n" +
            "Это плагин-движок для шахматных программ.\n" +
            "Откройте DroidFish, Chess for Android или Analyze This " +
            "и выберите «Aeterna Lyra 2.0» в списке OEX-движков."
        );
        setContentView(tv);
    }
}