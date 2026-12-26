package app.yadoma.music.rr;

import android.app.Activity;
import android.app.PendingIntent;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageInfo;
import android.content.pm.PackageInstaller;
import android.content.pm.PackageManager;
import android.content.pm.Signature;
import android.net.Uri;
import android.os.Build;
import android.provider.Settings;
import android.widget.Toast;

import java.io.File;
import java.io.FileInputStream;
import java.io.OutputStream;
import java.util.Arrays;
import java.util.HashSet;
import java.util.zip.ZipFile;

/** Только обновление собственного пакета по запросу пользователя. */
public final class UpdateInstaller extends BroadcastReceiver {
    private static final String RESULT = "update.RESULT";

    // 0 — установка разрешена, 1 — открыли настройки, 2 — пользователь отказался.
    public static int permission(Activity activity, boolean ask) {
        if (activity.getPackageManager().canRequestPackageInstalls()) return 0;
        if (!ask) return 2;
        if (!activity.hasWindowFocus()) return 3;
        Intent intent = new Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                Uri.parse("package:" + activity.getPackageName()));
        try {
            activity.startActivity(intent);
        } catch (android.content.ActivityNotFoundException e) {
            activity.startActivity(new Intent(Settings.ACTION_SECURITY_SETTINGS));
        }
        return 1;
    }

    @SuppressWarnings("deprecation")
    private static Signature[] signers(PackageInfo info) {
        if (Build.VERSION.SDK_INT < 28) return info.signatures;
        return info.signingInfo == null ? null : info.signingInfo.getApkContentsSigners();
    }

    @SuppressWarnings("deprecation")
    private static long version(PackageInfo info) {
        return Build.VERSION.SDK_INT >= 28 ? info.getLongVersionCode() : info.versionCode;
    }

    @SuppressWarnings("deprecation")
    static String verify(Context context, File apk, String release, String abi) throws Exception {
        PackageManager pm = context.getPackageManager();
        int flags = Build.VERSION.SDK_INT >= 28 ? PackageManager.GET_SIGNING_CERTIFICATES : PackageManager.GET_SIGNATURES;
        PackageInfo current = pm.getPackageInfo(context.getPackageName(), flags);
        PackageInfo next = pm.getPackageArchiveInfo(apk.getAbsolutePath(), flags);
        if (next == null || !context.getPackageName().equals(next.packageName))
            return "APK для другого приложения или повреждён";
        if (!release.equals(next.versionName) || version(next) <= version(current))
            return "Версия APK не соответствует обновлению";
        if (next.applicationInfo == null || next.applicationInfo.minSdkVersion > Build.VERSION.SDK_INT)
            return "Для этой версии нужна более новая Android";
        Signature[] trusted = signers(current);
        Signature[] received = signers(next);
        if (trusted == null || trusted.length == 0 || received == null
                || !new HashSet<>(Arrays.asList(trusted)).equals(new HashSet<>(Arrays.asList(received))))
            return "Подпись APK не совпадает с установленной версией";
        try (ZipFile zip = new ZipFile(apk)) {
            if (zip.getEntry("lib/" + abi + "/libyamusic.so") == null
                    || zip.getEntry("lib/" + abi + "/libc++_shared.so") == null)
                return "APK не подходит для этого устройства";
        }
        return "";
    }

    // Вызывается из фонового потока. Путь к файлу задан приложением, а не сервером.
    public static String install(Activity activity, String release, String abi) {
        File apk = new File(activity.getCacheDir(), "tv-update.apk");
        try {
            String error = verify(activity, apk, release, abi);
            if (!error.isEmpty()) return error;
            if (!activity.hasWindowFocus()) return "Вернитесь к обновлениям и нажмите ОК ещё раз";
            PackageInstaller installer = activity.getPackageManager().getPackageInstaller();
            PackageInstaller.SessionParams params = new PackageInstaller.SessionParams(
                    PackageInstaller.SessionParams.MODE_FULL_INSTALL);
            params.setAppPackageName(activity.getPackageName());
            params.setSize(apk.length());
            if (Build.VERSION.SDK_INT >= 31)
                params.setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_REQUIRED);
            int id = installer.createSession(params);
            boolean submitted = false;
            try (PackageInstaller.Session session = installer.openSession(id)) {
                try (FileInputStream in = new FileInputStream(apk);
                     OutputStream out = session.openWrite("base.apk", 0, apk.length())) {
                    byte[] buffer = new byte[64 * 1024];
                    int n;
                    while ((n = in.read(buffer)) != -1) out.write(buffer, 0, n);
                    session.fsync(out);
                }
                // Android дописывает статус и Intent подтверждения в явный PendingIntent.
                Intent reply = new Intent(activity, UpdateInstaller.class).setAction(RESULT);
                int flags = PendingIntent.FLAG_UPDATE_CURRENT;
                if (Build.VERSION.SDK_INT >= 31) flags |= PendingIntent.FLAG_MUTABLE;
                PendingIntent status = PendingIntent.getBroadcast(activity, id, reply, flags);
                session.commit(status.getIntentSender());
                submitted = true;
            } finally {
                if (!submitted) installer.abandonSession(id);
            }
            return "";
        } catch (Exception e) {
            return "Не удалось передать APK установщику Android";
        }
    }

    @Override public void onReceive(Context context, Intent result) {
        if (!RESULT.equals(result.getAction())) return;
        int status = result.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE);
        if (status == PackageInstaller.STATUS_SUCCESS) return;
        if (status == PackageInstaller.STATUS_PENDING_USER_ACTION) {
            Intent confirm = result.getParcelableExtra(Intent.EXTRA_INTENT);
            if (confirm != null) {
                try {
                    context.startActivity(confirm.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
                    return;
                } catch (RuntimeException ignored) { }
            }
        }
        String message = status == PackageInstaller.STATUS_FAILURE_ABORTED ? "Установка отменена"
                : status == PackageInstaller.STATUS_FAILURE_STORAGE ? "Недостаточно места для обновления"
                : "Android не смог установить обновление";
        Toast.makeText(context, message, Toast.LENGTH_LONG).show();
    }
}
