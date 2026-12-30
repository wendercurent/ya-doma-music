package app.yadoma.music.rr;

import android.security.keystore.KeyGenParameterSpec;
import android.security.keystore.KeyProperties;
import android.util.Base64;

import java.nio.charset.StandardCharsets;
import java.security.KeyStore;
import java.util.Arrays;

import javax.crypto.Cipher;
import javax.crypto.KeyGenerator;
import javax.crypto.SecretKey;
import javax.crypto.spec.GCMParameterSpec;

/** В файле настроек остаются только зашифрованные значения. Ключи локальны для установки. */
public final class SessionSecrets {
    private static final String PROVIDER = "AndroidKeyStore";
    private static final String CIPHER = "AES/GCM/NoPadding";
    private static final int IV_BYTES = 12;

    private static KeyStore store() throws Exception {
        KeyStore store = KeyStore.getInstance(PROVIDER);
        store.load(null);
        return store;
    }

    private static String alias(String slot) {
        if (!"token".equals(slot) && !"refresh".equals(slot)) {
            throw new IllegalArgumentException("Invalid session key");
        }
        return "music.session." + slot;
    }

    public static synchronized String seal(String slot, String value) throws Exception {
        String name = alias(slot);
        SecretKey key = (SecretKey) store().getKey(name, null);
        if (key == null) {
            KeyGenerator generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, PROVIDER);
            generator.init(new KeyGenParameterSpec.Builder(name,
                    KeyProperties.PURPOSE_ENCRYPT | KeyProperties.PURPOSE_DECRYPT)
                    .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                    .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                    .build());
            key = generator.generateKey();
        }
        Cipher cipher = Cipher.getInstance(CIPHER);
        cipher.init(Cipher.ENCRYPT_MODE, key);
        byte[] iv = cipher.getIV();
        if (iv.length != IV_BYTES) {
            throw new IllegalStateException("Unsupported IV length");
        }
        byte[] data = cipher.doFinal(value.getBytes(StandardCharsets.UTF_8));
        byte[] packed = Arrays.copyOf(iv, iv.length + data.length);
        System.arraycopy(data, 0, packed, iv.length, data.length);
        return "v1:" + slot + ":" + Base64.encodeToString(packed, Base64.NO_WRAP);
    }

    public static synchronized String open(String value) throws Exception {
        String[] parts = value.split(":", 3);
        if (parts.length != 3 || !"v1".equals(parts[0])) {
            return null;
        }
        SecretKey key = (SecretKey) store().getKey(alias(parts[1]), null);
        if (key == null) {
            return null;
        }
        byte[] packed = Base64.decode(parts[2], Base64.NO_WRAP);
        if (packed.length < IV_BYTES + 16) {
            return null;
        }
        Cipher cipher = Cipher.getInstance(CIPHER);
        cipher.init(Cipher.DECRYPT_MODE, key, new GCMParameterSpec(128, packed, 0, IV_BYTES));
        return new String(cipher.doFinal(packed, IV_BYTES, packed.length - IV_BYTES), StandardCharsets.UTF_8);
    }

    public static synchronized void forget(String slot) throws Exception {
        store().deleteEntry(alias(slot));
    }
}
