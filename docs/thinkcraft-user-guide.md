# ThinkCraft user guide

ThinkCraft adds workbook links, chart editing, and data-driven annotations to ArtCraft’s DeckCraft presentation editor. This guide covers the Windows build. [Build ThinkCraft from source](../README.md#build-and-run-on-windows) if you don’t have it yet. Use **ThinkCraft DeckCraft** from the Windows Start menu if it’s installed, or open the `deckcraft.exe` you built with `thinkcraft-local`.

## Make your first chart

1. Create a presentation and go to the slide where you want the chart.
2. Select **ThinkCraft → New Chart**. Open **Columns and bars** and choose **Clustered Column**.
3. Select the chart and open **ThinkCraft → Data**. Copy the tab-separated table below into the data editor, replacing the sample data.
4. Select **Apply data to selected chart**.

```tsv
Quarter	Actual	Plan
Q1	100	105
Q2	115	110
Q3	124	120
Q4	138	130
```

Put series names in the first row and category names in the first column. The **Chart** tab changes the chart type and shows options for the selected chart. For a combo chart, it lets you set each series’ type and value axis. For a waterfall, mark the total bars under **Waterfall totals**. For a scatter or bubble chart, use a point column and series headers such as `Actual [X]`, `Actual [Y]`, and `Actual [Size]` for bubbles.

## Link a chart to a workbook

1. In GridCraft, place the example table in `A1:C5` and save a local `.xlsx` workbook. ThinkCraft also accepts saved `.xlsm` workbooks.
2. In ThinkCraft DeckCraft, select your chart and open **ThinkCraft → Link**.
3. Select **Choose workbook…**, open the file, and choose the worksheet from **Sheet**.
4. Enter `A1:C5` in **Data range**, or use **Pick range** and select opposite corners of the range. Include the headers and category column. If the worksheet contains one eligible table, ThinkCraft can suggest its range.
5. Select **Preview saved values**. Check the sheet, range, and preview summary, then select **Apply to selected chart**.

ThinkCraft reads the workbook’s saved values. After editing or recalculating the workbook in GridCraft, save it and choose **Refresh from linked workbook** in DeckCraft. To review several charts or linked text fields together, use **Preview selected linked objects** or **Preview all linked objects**, then **Apply batch preview atomically** when the preview is ready.

Under **Optional link settings**, use **Category IDs** and **Series IDs** for stable keys when source labels may be renamed or reordered. The IDs must be unique within each set and match the chart data’s row or series order. **Period check** and **Unit check** can point to single cells for detecting changes in reporting period or units during a preview.

### Link text on a slide

Select the text to replace inside a text box. Open **ThinkCraft → Link**, choose a workbook and sheet, and use **Pick cell** to select the source cell. Select **Preview workbook value**, then **Bind selected text**. The rest of the text box remains editable. Use the linked text controls under **Link** to preview refreshes or reset a literal override to the latest source value.

## Edit a chart on the slide

Select a chart, then click an element such as a column, data label, title, legend, or annotation. Use **Edit elements** to choose from a list. The editor shows the settings that apply to the selected element, such as fill, font, size, label text, or position. Select **Apply format** to save formatting changes.

Drag a supported bar, column, or plotted point to change its value in a chart with local data. For a workbook-linked chart, change the value in the source workbook, save it, and refresh the chart. Use **Ctrl+Z** to undo an edit.

## Annotate your chart

Select a chart and open **ThinkCraft → Annotations**.

| To show | What to do |
| --- | --- |
| Difference between two points | Choose **Add annotation → Difference arrow**, select the two series and category pairs, then select **Add to chart**. |
| Compound annual growth | Choose **Add annotation → CAGR arrow**, select two positive values, and enter the number of years between them. |
| Target or benchmark | Choose **Add annotation → Value line** and enter a value and an optional label. Drag the line to a plotted point to make it follow that value, or to a value-axis tick to set a fixed reference. |
| A shortened value axis | Under **Axis break**, choose **Trim bottom** or **Skip interval**, enter the bounds, and select **Apply axis break**. Axis breaks use a linear primary value axis without a secondary axis. |

Select a difference or CAGR arrow on the chart to reveal its endpoint handles. Drag a handle onto another valid plotted point to reattach it. Dropping in empty space keeps the original attachment. Drag an annotation caption to a highlighted position on its mark, or use **Label position** to select **Start**, **Center**, or **End**.

## Save and share

- Save a working copy as `.deckcraft` for continued editing.
- Use **File → Save As** to save a `.pptx` for sharing. Charts with ThinkCraft-specific annotations or formatting include a rendered preview for PowerPoint. When you reopen that file in ThinkCraft DeckCraft, the chart and its settings are editable again.
- Workbook links refer to local files. For a collaborator to refresh the data, provide the workbook separately. If it’s stored elsewhere on their machine, choose the new file in **Link**, confirm the sheet and range, preview, and apply the mapping.

## If a link or annotation doesn’t work

- **The file picker or preview rejects the source.** Choose a saved `.xlsx` or `.xlsm` workbook. A presentation file can’t supply worksheet values.
- **The preview shows old values.** Save the workbook again after edits or recalculation, then refresh the chart.
- **A drop doesn’t attach.** Aim at a visible plotted point and choose a different endpoint on the same value axis. Use **Annotations** to see the saved series and category references.

[Back to the ThinkCraft README](../README.md)
