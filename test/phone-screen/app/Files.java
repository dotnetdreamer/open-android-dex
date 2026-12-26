package com.ccrstech.openandroiddex.dragtest;

import android.content.ContentProvider;
import android.content.ContentValues;
import android.database.Cursor;
import android.database.MatrixCursor;
import android.net.Uri;
import android.os.ParcelFileDescriptor;
import android.provider.OpenableColumns;

import java.io.File;
import java.io.FileNotFoundException;
import java.io.FileOutputStream;
import java.io.IOException;

/** The app's one file, as a gallery offers a picture: 100000 bytes, byte j being (j * 31 + 3) & 0xff. */
public class Files extends ContentProvider {

    static final Uri PICTURE = Uri.parse("content://com.ccrstech.openandroiddex.dragtest.files/picture");
    private static final int SIZE = 100_000;

    @Override
    public boolean onCreate() {
        return true;
    }

    private File file() throws FileNotFoundException {
        File f = new File(getContext().getCacheDir(), "picture");
        if (f.length() == SIZE) return f;
        byte[] b = new byte[SIZE];
        for (int j = 0; j < SIZE; j++) b[j] = (byte) (j * 31 + 3);
        try (FileOutputStream out = new FileOutputStream(f)) {
            out.write(b);
        } catch (IOException e) {
            throw new FileNotFoundException(e.toString());
        }
        return f;
    }

    @Override
    public ParcelFileDescriptor openFile(Uri uri, String mode) throws FileNotFoundException {
        return ParcelFileDescriptor.open(file(), ParcelFileDescriptor.MODE_READ_ONLY);
    }

    @Override
    public Cursor query(Uri uri, String[] projection, String selection, String[] args, String sort) {
        MatrixCursor c = new MatrixCursor(new String[]{OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE});
        c.addRow(new Object[]{"dragged.png", SIZE});
        return c;
    }

    @Override
    public String getType(Uri uri) {
        return "image/png";
    }

    @Override
    public Uri insert(Uri uri, ContentValues values) {
        return null;
    }

    @Override
    public int delete(Uri uri, String selection, String[] args) {
        return 0;
    }

    @Override
    public int update(Uri uri, ContentValues values, String selection, String[] args) {
        return 0;
    }
}
